//! The RTL8922A firmware file (rtw89/rtw8922a_fw-3.bin): the multi-firmware
//! header picks the image for the chip's cut, each image has a version 1
//! header (fw.c, rtw89_fw_hdr_parser_v1) with its sections and, for a chip
//! with secure boot, a pool of signatures; after the images come the
//! "elements" (the baseband processor's firmware, the BB and RF tables).

use alloc::vec::Vec;

const MFW_SIG: u8 = 0xFF;
/// The ordinary Wi-Fi firmware (rtw8922a does not try the CE variant).
pub const TYPE_NORMAL: u8 = 1;
/// The security section: signatures follow its data.
pub const SECURITY_SECTION: u8 = 9;
/// Bytes of a section in one download packet (FWDL_SECTION_PER_PKT_LEN).
pub const PART_LEN: usize = 2020;
/// rtw89_fw_hdr_section_info array size.
pub const MAX_SECTIONS: usize = 10;
const CHECKSUM_LEN: usize = 8;
const SIG_LEN: usize = 512;
const SIG_CHECKSUM_LEN: usize = 8;
const MSS_SIGNATURE: [u8; 8] = *b"MSSKPOOL";
const MSS_HDR_LEN: usize = 32;
const DEFKEYSETS_SIZE: usize = 8;
const ELEMENT_ALIGN: usize = 16;
/// id, size, version, 12 reserved bytes, then 8 bytes of the kind's own
/// before the contents.
const ELEMENT_HDR_LEN: usize = 32;

pub fn le32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

/// One image of the multi-firmware file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub cv: u8,
    pub kind: u8,
    pub mp: bool,
    pub offset: usize,
    pub size: usize,
}

pub fn entries(file: &[u8]) -> Result<Vec<Entry>, &'static str> {
    if file.first() != Some(&MFW_SIG) {
        return Err("not a multi-firmware file");
    }
    let count = *file.get(1).ok_or("file too short")? as usize;
    if count == 0 {
        return Err("no firmware in the file");
    }
    let mut out = Vec::new();
    for i in 0..count {
        let at = 16 + i * 16;
        let e = file.get(at..at + 16).ok_or("header truncated")?;
        let offset = le32(e, 4).unwrap_or(0) as usize;
        let size = le32(e, 8).unwrap_or(0) as usize;
        if offset.checked_add(size).is_none_or(|end| end > file.len()) {
            return Err("an image lies outside the file");
        }
        out.push(Entry { cv: e[0], kind: e[1], mp: e[2] != 0, offset, size });
    }
    Ok(out)
}

/// The image of type `kind` for chip cut `cv`: the highest cut not above it.
pub fn select(file: &[u8], cv: u8) -> Result<&[u8], &'static str> {
    let best = entries(file)?
        .into_iter()
        .filter(|e| e.kind == TYPE_NORMAL && !e.mp && e.cv <= cv)
        .max_by_key(|e| e.cv)
        .ok_or("no firmware for this chip cut")?;
    Ok(&file[best.offset..best.offset + best.size])
}

/// What the efuse says about secure boot (rtw89_efuse_read_fw_secure_be).
/// `None` elsewhere means the chip does not ask for a signature choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Secure {
    /// The signature version the chip wants (0x8000100 or 0xC000180).
    pub sb_sel_mgn: u32,
    /// Development type 0-3, or [`MSS_DEV_FWSEC_DEF`].
    pub mss_dev_type: u32,
    pub cust_idx: u32,
    pub key_num: u32,
}

pub const MSS_DEV_FWSEC_DEF: u32 = 0xFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub kind: u8,
    pub addr: u32,
    /// Offset of the data in the image.
    pub offset: usize,
    pub len: usize,
    pub redl: bool,
    /// Not sent: a second security section, or one for another chip.
    pub ignore: bool,
    /// The signature that replaces the end of the section, offset and length
    /// in the image.
    pub key: Option<(usize, usize)>,
}

#[derive(Debug)]
pub struct Image<'a> {
    pub data: &'a [u8],
    pub version: [u8; 4],
    pub commit: u32,
    pub header_len: usize,
    pub dynamic_len: usize,
    pub sections: Vec<Section>,
}

/// The key of a secure chip inside a pool (__get_mssc_key_idx): the index
/// among the pool's keys, from the bits set before its bit in the table.
fn key_index(sec: &Secure, table: &[u8], defen: bool, cust_max: usize, key_max: usize) -> Option<usize> {
    let cust = sec.cust_idx as usize;
    let num = sec.key_num as usize;
    let sel = if sec.mss_dev_type == MSS_DEV_FWSEC_DEF {
        if !defen {
            return None;
        }
        cust * key_max + num
    } else {
        let base = if defen { DEFKEYSETS_SIZE << 3 } else { 0 };
        base + sec.mss_dev_type as usize * key_max * cust_max + cust * key_max + num
    };
    let byte = *table.get(sel >> 3)?;
    let bit = sel & 7;
    if byte & (1 << bit) == 0 {
        return None;
    }
    let before: u32 = table[..sel >> 3].iter().map(|b| b.count_ones()).sum();
    Some((before + (byte & ((1 << bit) - 1)).count_ones()) as usize)
}

/// Parses an image with a version 1 header; `secure` chooses the signature.
pub fn parse<'a>(fw: &'a [u8], secure: Option<&Secure>) -> Result<Image<'a>, &'static str> {
    let w = |i: usize| le32(fw, i * 4).ok_or("header truncated");
    let (w1, w2, w3, w5, w6, w7) = (w(1)?, w(2)?, w(3)?, w(5)?, w(6)?, w(7)?);
    if w3 >> 24 != 1 {
        return Err("unknown firmware header format");
    }
    let count = ((w6 >> 8) & 0xFF) as usize;
    if count == 0 || count > MAX_SECTIONS {
        return Err("bad number of sections");
    }
    let checksum = w6 & (1 << 24) != 0;
    let base = 48 + count * 16;
    if base > fw.len() {
        return Err("header truncated");
    }
    let (header_len, dynamic_len) = if w7 & (1 << 16) != 0 {
        let len = (w5 >> 16) as usize;
        let dynamic = le32(fw, base).ok_or("header truncated")? as usize;
        if len < base || len - base != dynamic || len > fw.len() {
            return Err("bad dynamic header");
        }
        (len, dynamic)
    } else {
        (base, 0)
    };
    let mut at = header_len;
    let mut secure_seen = false;
    let mut had_security = false;
    let mut sections = Vec::new();
    for i in 0..count {
        let h = 48 + i * 16;
        let s0 = le32(fw, h).ok_or("header truncated")?;
        let s1 = le32(fw, h + 4).ok_or("header truncated")?;
        let s2 = le32(fw, h + 8).ok_or("header truncated")?;
        let kind = ((s1 >> 24) & 0xF) as u8;
        let mut len = (s1 & 0xFF_FFFF) as usize;
        if s1 & (1 << 28) != 0 {
            len += CHECKSUM_LEN;
        }
        if at + len > fw.len() {
            return Err("a section lies outside the image");
        }
        let mut s = Section { kind, addr: s0, offset: at, len, redl: s1 & (1 << 29) != 0, ignore: false, key: None };
        let mut sig_len = 0;
        if kind == SECURITY_SECTION {
            had_security = true;
            let mssc = (s2 & 0xFF) as usize;
            if mssc == 0xFF {
                let pool = at + len;
                let h = fw.get(pool..pool + MSS_HDR_LEN).ok_or("key pool truncated")?;
                if h[..8] != MSS_SIGNATURE {
                    return Err("bad key pool signature");
                }
                let key_raw = le32(h, 12).unwrap_or(0) as usize;
                let defen = h[16] != 0;
                if h[20] != 0 {
                    return Err("unknown key pool table");
                }
                let dev_max = h[21] as usize;
                let pairs = le16(h, 22).unwrap_or(0) as usize;
                let cust_max = le16(h, 24).unwrap_or(0) as usize;
                let key_max = le16(h, 26).unwrap_or(0) as usize;
                let mut table = (key_max * cust_max * dev_max) >> 3;
                if defen {
                    table += DEFKEYSETS_SIZE;
                }
                if table + MSS_HDR_LEN != key_raw {
                    return Err("bad key pool");
                }
                let mut sign = (le16(fw, at + 60).ok_or("security section truncated")? >> 2) as usize;
                if sign == 0 {
                    sign = SIG_LEN;
                }
                if checksum {
                    sign += SIG_CHECKSUM_LEN;
                }
                sig_len = MSS_HDR_LEN + table + pairs * sign;
                if pool + sig_len > fw.len() {
                    return Err("key pool truncated");
                }
                let mut ignore = false;
                if let Some(sec) = secure {
                    let ver = le32(fw, at + 58).ok_or("security section truncated")?;
                    let idx = if ver != 0 && ver != sec.sb_sel_mgn {
                        None
                    } else {
                        key_index(sec, &fw[pool + MSS_HDR_LEN..pool + MSS_HDR_LEN + table], defen, cust_max, key_max)
                    };
                    match idx {
                        Some(n) => {
                            let k = pool + key_raw + sign * n;
                            if n >= pairs || k + sign > fw.len() || sign > len {
                                return Err("a key outside the pool");
                            }
                            s.key = Some((k, sign));
                        }
                        None => ignore = true,
                    }
                }
                if ignore || secure_seen {
                    s.ignore = true;
                } else {
                    secure_seen = true;
                }
            } else {
                sig_len = mssc * SIG_LEN;
                if checksum {
                    sig_len += mssc * SIG_CHECKSUM_LEN;
                }
                // Which of these an unformatted pool gives a secure chip
                // is chosen by an efuse index the v1 files do not use.
                if secure.is_some() {
                    return Err("secure boot with an unformatted key pool");
                }
                secure_seen = true;
            }
        }
        if at + len + sig_len > fw.len() {
            return Err("a section lies outside the image");
        }
        at += len + sig_len;
        sections.push(s);
    }
    if at != fw.len() {
        return Err("the sections do not fill the image");
    }
    if secure.is_some() && had_security && !secure_seen {
        return Err("no signature for this chip in the firmware");
    }
    Ok(Image { data: fw, version: w1.to_le_bytes(), commit: w2, header_len, dynamic_len, sections })
}

/// The header as it is sent (__rtw89_fw_download_tweak_hdr_v1): without
/// the dynamic header, the packet size written in, the ignored sections'
/// entries removed.
pub fn download_header(img: &Image<'_>) -> Vec<u8> {
    let mut h = img.data[..img.header_len - img.dynamic_len].to_vec();
    let w7 = (le32(&h, 28).unwrap_or(0) & 0xFFFF_0000) | PART_LEN as u32;
    h[28..32].copy_from_slice(&w7.to_le_bytes());
    let mut out = h[..48].to_vec();
    let mut n = 0u32;
    for (i, s) in img.sections.iter().enumerate() {
        if !s.ignore {
            out.extend_from_slice(&h[48 + i * 16..64 + i * 16]);
            n += 1;
        }
    }
    let w6 = (le32(&h, 24).unwrap_or(0) & !0xFF00) | n << 8;
    out[24..28].copy_from_slice(&w6.to_le_bytes());
    out
}

/// The packets of a section (__rtw89_fw_download_main): its data in pieces
/// of [`PART_LEN`]; a section of one packet carries the chosen signature over
/// its end (rtw89 copies it only then).
pub fn packets<'a>(img: &'a Image<'_>, s: &'a Section) -> impl Iterator<Item = Vec<u8>> + 'a {
    let data = &img.data[s.offset..s.offset + s.len];
    data.chunks(PART_LEN).map(move |c| {
        let mut p = c.to_vec();
        if let Some((at, len)) = s.key.filter(|&(_, len)| data.len() <= PART_LEN && len <= p.len()) {
            let start = p.len() - len;
            p[start..].copy_from_slice(&img.data[at..at + len]);
        }
        p
    })
}

/// Elements (enum rtw89_fw_element_id).
pub const ELEMENT_BBMCU0: u32 = 0;
pub const ELEMENT_BB_REG: u32 = 2;
pub const ELEMENT_BB_GAIN: u32 = 3;
pub const ELEMENT_RADIO_A: u32 = 4;
pub const ELEMENT_RADIO_B: u32 = 5;
pub const ELEMENT_RF_NCTL: u32 = 8;
pub const ELEMENT_TXPWR_BYRATE: u32 = 9;
pub const ELEMENT_TXPWR_TRK: u32 = 18;
pub const ELEMENT_TXPWR_LMT_2GHZ: u32 = 10;
pub const ELEMENT_TXPWR_LMT_5GHZ: u32 = 11;
pub const ELEMENT_TXPWR_LMT_RU_2GHZ: u32 = 13;
pub const ELEMENT_TXPWR_LMT_RU_5GHZ: u32 = 14;
pub const ELEMENT_TX_SHAPE_LMT: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Element {
    pub id: u32,
    /// The first byte after the common header: a BBMCU image's chip cut, a
    /// radio table's path.
    pub idx: u8,
    /// Where the contents start in the file, and their size.
    pub offset: usize,
    pub size: usize,
}

pub fn elements(file: &[u8]) -> Vec<Element> {
    let Some(last) = entries(file).ok().and_then(|l| l.iter().map(|e| e.offset + e.size).max()) else { return Vec::new() };
    let mut at = last.next_multiple_of(ELEMENT_ALIGN);
    let mut out = Vec::new();
    while at + ELEMENT_HDR_LEN <= file.len() {
        let (Some(id), Some(size)) = (le32(file, at), le32(file, at + 4)) else { break };
        let size = size as usize;
        if size > file.len() - at - ELEMENT_HDR_LEN {
            break;
        }
        out.push(Element { id, idx: file[at + 24], offset: at + ELEMENT_HDR_LEN, size });
        at = (at + ELEMENT_HDR_LEN + size).next_multiple_of(ELEMENT_ALIGN);
    }
    out
}

/// The baseband processor's firmware for the chip's cut: the first one
/// whose cut is not above it (rtw89_build_fw_bbmcu).
pub fn bbmcu(file: &[u8], cv: u8) -> Option<&[u8]> {
    elements(file).into_iter().find(|e| e.id == ELEMENT_BBMCU0 && cv >= e.idx).map(|e| &file[e.offset..e.offset + e.size])
}

/// The (address, value) pairs of a register table element.
pub fn table(file: &[u8], id: u32) -> Option<Vec<(u32, u32)>> {
    let e = elements(file).into_iter().find(|e| e.id == id)?;
    let data = &file[e.offset..e.offset + e.size];
    Some(data.as_chunks::<8>().0.iter().map(|c| (le32(c, 0).unwrap_or(0), le32(c, 4).unwrap_or(0))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &[u8] = include_bytes!("../firmware/rtw8922a_fw-3.bin");

    #[test]
    fn shipped_file() {
        let list = entries(FILE).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0], Entry { cv: 1, kind: TYPE_NORMAL, mp: false, offset: 64, size: 420568 });
        let fw = select(FILE, 1).unwrap();
        let img = parse(fw, None).unwrap();
        // WHENCE: version 0.35.71.0.
        assert_eq!(img.version, [0, 35, 71, 0]);
        assert_eq!((img.header_len, img.dynamic_len, img.sections.len()), (192, 80, 4));
        assert_eq!(img.sections[0].addr, 0x2010_0000);
        assert_eq!(img.sections[2].kind, SECURITY_SECTION);
        // Without secure boot the second security section is not sent.
        assert!(!img.sections[2].ignore && img.sections[3].ignore);
        let h = download_header(&img);
        assert_eq!(h.len(), 112 - 16);
        assert_eq!(le32(&h, 24).unwrap() & 0xFF00, 3 << 8);
        assert_eq!(le32(&h, 28).unwrap() & 0xFFFF, 2020);
        let sent: usize = packets(&img, &img.sections[0]).map(|p| p.len()).sum();
        assert_eq!(sent, img.sections[0].len);
        // Cut 0 has no ordinary firmware.
        assert!(select(FILE, 0).is_err());
    }

    #[test]
    fn secure_key_selection() {
        let fw = select(FILE, 1).unwrap();
        let sec = Secure { sb_sel_mgn: 0x800_0100, mss_dev_type: 0, cust_idx: 0, key_num: 0 };
        match parse(fw, Some(&sec)) {
            Ok(img) => {
                let used: Vec<_> = img.sections.iter().filter(|s| s.kind == SECURITY_SECTION && !s.ignore).collect();
                assert_eq!(used.len(), 1);
                assert!(used[0].key.is_some());
            }
            Err(e) => assert_eq!(e, "no signature for this chip in the firmware"),
        }
        // A table with bits 1 and 3 set: bit 3 is the second key.
        let sec = Secure { sb_sel_mgn: 0, mss_dev_type: 0, cust_idx: 0, key_num: 3 };
        assert_eq!(key_index(&sec, &[0b1010], false, 1, 8), Some(1));
        assert_eq!(key_index(&Secure { key_num: 2, ..sec }, &[0b1010], false, 1, 8), None);
        assert_eq!(key_index(&Secure { mss_dev_type: MSS_DEV_FWSEC_DEF, ..sec }, &[0b1010], false, 1, 8), None);
    }

    #[test]
    fn elements_of_the_shipped_file() {
        let e = elements(FILE);
        let size = |id| e.iter().find(|e| e.id == id).map(|e| e.size);
        assert_eq!(size(ELEMENT_BB_REG), Some(4320));
        assert_eq!(size(ELEMENT_RADIO_A), Some(30688));
        assert_eq!(size(ELEMENT_RADIO_B), Some(30944));
        assert_eq!(size(ELEMENT_RF_NCTL), Some(9616));
        for cv in [0, 1] {
            let m = bbmcu(FILE, cv).unwrap();
            assert!(parse(m, None).is_ok(), "BBMCU cut {cv}");
        }
        assert_eq!(bbmcu(FILE, 1).unwrap().len(), 39344);
        assert_eq!(table(FILE, ELEMENT_RF_NCTL).unwrap().len(), 1202);
    }

    #[test]
    fn bad_files() {
        assert!(entries(&[0; 32]).is_err());
        assert!(parse(&[0; 64], None).is_err());
        let fw = select(FILE, 1).unwrap();
        assert!(parse(&fw[..fw.len() - 1], None).is_err());
    }
}

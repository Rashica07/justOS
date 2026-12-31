//! Read-only UDF (ECMA-167 / OSTA UDF 1.02–2.60) file system for DVD and
//! Blu-ray discs.
//!
//! Supports Volume Recognition Sequence (`BEA01` + `NSR02`/`NSR03`), Anchor
//! Volume Descriptor Pointer (sector 256), Primary / Partition / Logical Volume
//! Descriptors, File Set Descriptor, File Entry (261) and Extended File Entry
//! (266) with short allocation descriptors, long allocation descriptors, and
//! inline embedded data, plus OSTA CS0 compressed Unicode filenames.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use justfs::{BlockDevice, DirEntry, Error, FileSystem, Kind, Node, NodeId, Result, BLOCK_SIZE, ROOT};

const VRS_START_BYTE: u64 = 32768;
const VRS_STEP: u64 = 2048;
const AVDP_SECTOR: u64 = 256;

const TAG_PVD: u16 = 1;
const TAG_AVDP: u16 = 2;
const TAG_PD: u16 = 5;
const TAG_LVD: u16 = 6;
const TAG_TD: u16 = 8;
const TAG_FSD: u16 = 256;
const TAG_FID: u16 = 257;
const TAG_FE: u16 = 261;
const TAG_EFE: u16 = 266;

const FT_DIR: u8 = 4;
const FT_FILE: u8 = 5;

#[derive(Clone)]
struct UdfNode {
    icb_block: u32,
    size: u64,
    is_dir: bool,
    parent: NodeId,
}

#[derive(Clone)]
enum DataLoc {
    Inline(Vec<u8>),
    Extents(Vec<(u32, u32)>), // (partition-relative logical block, byte length)
}

/// Mounted read-only UDF volume.
pub struct UdfFs {
    dev: Box<dyn BlockDevice + Send>,
    label: String,
    block_size: u32,
    part_start: u32,
    part_len: u32,
    /// `ROOT` (1) is the root directory (index 0 unused to match `justfs::ROOT`).
    nodes: Vec<UdfNode>,
}

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn le64(b: &[u8]) -> u64 {
    u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

fn read_bytes(dev: &mut dyn BlockDevice, byte_offset: u64, out: &mut [u8]) -> Result<()> {
    let mut blk = [0u8; BLOCK_SIZE];
    let mut pos = 0usize;
    while pos < out.len() {
        let abs = byte_offset + pos as u64;
        let block_idx = abs / BLOCK_SIZE as u64;
        let in_block = (abs % BLOCK_SIZE as u64) as usize;
        dev.read_block(block_idx, &mut blk)?;
        let take = (BLOCK_SIZE - in_block).min(out.len() - pos);
        out[pos..pos + take].copy_from_slice(&blk[in_block..in_block + take]);
        pos += take;
    }
    Ok(())
}

/// Checks an ECMA-167 16-byte descriptor tag checksum and returns its tag ID.
fn tag_id(buf: &[u8]) -> Option<u16> {
    if buf.len() < 16 {
        return None;
    }
    let mut sum = 0u8;
    for (i, &b) in buf[..16].iter().enumerate() {
        if i != 4 {
            sum = sum.wrapping_add(b);
        }
    }
    if sum != buf[4] {
        return None;
    }
    Some(le16(&buf[0..2]))
}

/// Decodes OSTA CS0 compressed Unicode bytes (comp_id 8 = Latin-1, 16 = UTF-16BE).
fn decode_cs0(raw: &[u8]) -> String {
    if raw.is_empty() {
        return String::new();
    }
    match raw[0] {
        8 => raw[1..].iter().take_while(|&&b| b != 0).map(|&b| b as char).collect(),
        16 => {
            let mut s = String::new();
            for pair in raw[1..].as_chunks::<2>().0 {
                let code = u16::from_be_bytes([pair[0], pair[1]]);
                if code == 0 {
                    break;
                }
                if let Some(ch) = char::from_u32(u32::from(code)) {
                    s.push(ch);
                }
            }
            s
        }
        _ => String::from_utf8_lossy(raw).trim_matches('\0').into(),
    }
}

/// Decodes a fixed-width UDF dstring (last byte holds the actual byte length).
fn decode_dstring(field: &[u8]) -> String {
    let Some(&len) = field.last() else { return String::new() };
    let n = (len as usize).min(field.len().saturating_sub(1));
    if n == 0 {
        return String::new();
    }
    String::from(decode_cs0(&field[..n]).trim())
}

/// An extent that was never written: it reads as zeros.
const HOLE: u32 = u32::MAX;

/// The (block, bytes) of an allocation descriptor; none if it is empty.
fn extent(ad: &[u8]) -> Result<Option<(u32, u32)>> {
    let raw = le32(&ad[0..4]);
    let len = raw & 0x3FFF_FFFF;
    match raw >> 30 {
        _ if len == 0 => Ok(None),
        0 => Ok(Some((le32(&ad[4..8]), len))),
        // More descriptors in another block: not followed, so not a file to
        // show with wrong contents.
        3 => Err(Error::Corrupt),
        _ => Ok(Some((HOLE, len))),
    }
}

/// Fast probe for a UDF Volume Recognition Sequence (`BEA01` + `NSR02`/`NSR03`).
pub fn probe(dev: &mut dyn BlockDevice) -> bool {
    let mut sec = [0u8; 8];
    let mut saw_bea = false;
    for i in 0..32u64 {
        if read_bytes(dev, VRS_START_BYTE + i * VRS_STEP, &mut sec).is_err() {
            return false;
        }
        match &sec[1..6] {
            b"BEA01" => saw_bea = true,
            b"NSR02" | b"NSR03" if saw_bea => return true,
            b"TEA01" => return false,
            _ => {}
        }
    }
    false
}

impl UdfFs {
    /// Probes and mounts a read-only UDF volume.
    pub fn mount(mut dev: Box<dyn BlockDevice + Send>) -> Result<Self> {
        if !probe(&mut *dev) {
            return Err(Error::Corrupt);
        }
        // Try standard 2048-byte sector AVDP first, then 512-byte sector AVDP.
        let mut avdp = [0u8; 512];
        let mut sector_size = 2048u32;
        if read_bytes(&mut *dev, AVDP_SECTOR * 2048, &mut avdp).is_err() || tag_id(&avdp) != Some(TAG_AVDP) {
            sector_size = 512;
            read_bytes(&mut *dev, AVDP_SECTOR * 512, &mut avdp)?;
            if tag_id(&avdp) != Some(TAG_AVDP) {
                return Err(Error::Corrupt);
            }
        }
        let mvds_len = le32(&avdp[16..20]);
        let mvds_loc = le32(&avdp[20..24]);
        if mvds_len < 512 {
            return Err(Error::Corrupt);
        }

        let mut label = String::new();
        let mut block_size = sector_size;
        let mut part_start = 0u32;
        let mut part_len = 0u32;
        let mut fsd_loc = None;

        let count = (mvds_len / sector_size).min(64);
        let mut desc = vec![0u8; sector_size as usize];
        for i in 0..count {
            let off = (u64::from(mvds_loc) + u64::from(i)) * u64::from(sector_size);
            read_bytes(&mut *dev, off, &mut desc)?;
            let Some(tid) = tag_id(&desc) else { continue };
            match tid {
                TAG_PVD if label.is_empty() && desc.len() >= 56 => {
                    label = decode_dstring(&desc[24..56]);
                }
                TAG_PD if desc.len() >= 196 => {
                    part_start = le32(&desc[188..192]);
                    part_len = le32(&desc[192..196]);
                }
                TAG_LVD if desc.len() >= 264 => {
                    let lbs = le32(&desc[212..216]);
                    if (512..=8192).contains(&lbs) && lbs.is_power_of_two() {
                        block_size = lbs;
                    }
                    if label.is_empty() {
                        label = decode_dstring(&desc[84..212]);
                    }
                    let fsd_ad_len = le32(&desc[248..252]);
                    if fsd_ad_len >= 512 {
                        fsd_loc = Some(le32(&desc[252..256]));
                    }
                }
                TAG_TD => break,
                _ => {}
            }
        }
        let fsd_rel = fsd_loc.ok_or(Error::Corrupt)?;
        if part_len == 0 {
            return Err(Error::Corrupt);
        }

        let mut fsd = vec![0u8; block_size as usize];
        read_bytes(&mut *dev, (u64::from(part_start) + u64::from(fsd_rel)) * u64::from(block_size), &mut fsd)?;
        if tag_id(&fsd) != Some(TAG_FSD) || fsd.len() < 416 {
            return Err(Error::Corrupt);
        }
        let root_icb = le32(&fsd[404..408]);

        let mut fs = Self {
            dev,
            label,
            block_size,
            part_start,
            part_len,
            nodes: vec![UdfNode { icb_block: root_icb, size: 0, is_dir: true, parent: ROOT }; 2],
        };
        let (size, is_dir, _) = fs.parse_entry(root_icb)?;
        if !is_dir {
            return Err(Error::Corrupt);
        }
        fs.nodes[0].size = size;
        fs.nodes[1].size = size;
        Ok(fs)
    }

    fn block_off(&self, part_rel_block: u32) -> u64 {
        (u64::from(self.part_start) + u64::from(part_rel_block)) * u64::from(self.block_size)
    }

    fn parse_entry(&mut self, icb_block: u32) -> Result<(u64, bool, DataLoc)> {
        let mut buf = vec![0u8; self.block_size as usize];
        let off = self.block_off(icb_block);
        read_bytes(&mut *self.dev, off, &mut buf)?;
        let tid = tag_id(&buf).ok_or(Error::Corrupt)?;
        let (ea_off, ad_len_off, ad_base) = match tid {
            TAG_FE => (168usize, 172usize, 176usize),
            TAG_EFE => (208usize, 212usize, 216usize),
            _ => return Err(Error::Corrupt),
        };
        if buf.len() < ad_base {
            return Err(Error::Corrupt);
        }
        let file_type = buf[27];
        let icb_flags = le16(&buf[34..36]);
        let ad_type = icb_flags & 7;
        let size = le64(&buf[56..64]);
        let ea_len = le32(&buf[ea_off..ea_off + 4]) as usize;
        let ad_len = le32(&buf[ad_len_off..ad_len_off + 4]) as usize;
        let ad_start = ad_base.checked_add(ea_len).ok_or(Error::Corrupt)?;
        let ad_end = ad_start.checked_add(ad_len).ok_or(Error::Corrupt)?;
        if ad_end > buf.len() {
            return Err(Error::Corrupt);
        }
        let ad_slice = &buf[ad_start..ad_end];
        let is_dir = file_type == FT_DIR;
        if !is_dir && file_type != FT_FILE {
            return Err(Error::Corrupt);
        }

        let loc = match ad_type {
            3 => DataLoc::Inline(ad_slice.to_vec()),
            0 => {
                // Short allocation descriptors (8 bytes each)
                let mut exts = Vec::new();
                for chunk in ad_slice.as_chunks::<8>().0 {
                    exts.extend(extent(chunk)?);
                }
                DataLoc::Extents(exts)
            }
            1 => {
                // Long allocation descriptors (16 bytes each)
                let mut exts = Vec::new();
                for chunk in ad_slice.as_chunks::<16>().0 {
                    exts.extend(extent(chunk)?);
                }
                DataLoc::Extents(exts)
            }
            _ => return Err(Error::Corrupt),
        };
        Ok((size, is_dir, loc))
    }

    fn read_loc(&mut self, loc: &DataLoc, size: u64, offset: u64, out: &mut [u8]) -> Result<usize> {
        if offset >= size || out.is_empty() {
            return Ok(0);
        }
        let max_read = ((size - offset) as usize).min(out.len());
        match loc {
            DataLoc::Inline(data) => {
                let start = (offset as usize).min(data.len());
                let avail = data.len().saturating_sub(start).min(max_read);
                out[..avail].copy_from_slice(&data[start..start + avail]);
                Ok(avail)
            }
            DataLoc::Extents(exts) => {
                let mut copied = 0usize;
                let mut cursor = 0u64;
                for &(blk, len) in exts {
                    let ext_len = u64::from(len);
                    let ext_end = cursor + ext_len;
                    if ext_end <= offset {
                        cursor = ext_end;
                        continue;
                    }
                    let within = offset.saturating_sub(cursor);
                    let take = ((ext_len - within) as usize).min(max_read - copied);
                    let part = &mut out[copied..copied + take];
                    if blk == HOLE {
                        part.fill(0);
                    } else {
                        let byte_off = self.block_off(blk) + within;
                        read_bytes(&mut *self.dev, byte_off, part)?;
                    }
                    copied += take;
                    cursor = ext_end;
                    if copied >= max_read {
                        break;
                    }
                }
                Ok(copied)
            }
        }
    }

    fn alloc_node(&mut self, node: UdfNode) -> NodeId {
        if let Some(pos) = self.nodes.iter().skip(1).position(|n| n.icb_block == node.icb_block) {
            return pos as NodeId + 1;
        }
        let id = self.nodes.len() as NodeId;
        self.nodes.push(node);
        id
    }

    fn get_node(&self, id: NodeId) -> Result<UdfNode> {
        self.nodes.get(id as usize).cloned().ok_or(Error::NotFound)
    }

    fn read_dir_entries(&mut self, dir_id: NodeId) -> Result<Vec<DirEntry>> {
        let dir = self.get_node(dir_id)?;
        if !dir.is_dir {
            return Err(Error::NotDir);
        }
        let (size, _, loc) = self.parse_entry(dir.icb_block)?;
        let cap = (size as usize).min(4 * 1024 * 1024);
        let mut raw = vec![0u8; cap];
        let got = self.read_loc(&loc, size, 0, &mut raw)?;
        let raw = &raw[..got];

        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos + 38 <= raw.len() {
            if tag_id(&raw[pos..pos + 16]) != Some(TAG_FID) {
                break;
            }
            let chars = raw[pos + 18];
            let name_len = raw[pos + 19] as usize;
            let child_icb = le32(&raw[pos + 24..pos + 28]);
            let imp_len = le16(&raw[pos + 36..pos + 38]) as usize;
            let name_start = pos + 38 + imp_len;
            let name_end = name_start + name_len;
            if name_end > raw.len() {
                break;
            }
            let step = ((38 + imp_len + name_len) + 3) & !3;
            let deleted = chars & 0x04 != 0;
            let is_parent = chars & 0x08 != 0;
            if !deleted && !is_parent && name_len > 0 {
                let name = decode_cs0(&raw[name_start..name_end]);
                if !name.is_empty() {
                    if let Ok((csize, is_dir, _)) = self.parse_entry(child_icb) {
                        let node_id = self.alloc_node(UdfNode {
                            icb_block: child_icb,
                            size: csize,
                            is_dir,
                            parent: dir_id,
                        });
                        out.push(DirEntry {
                            name,
                            node: node_id,
                            kind: if is_dir { Kind::Dir } else { Kind::File },
                        });
                    }
                }
            }
            pos += step;
        }
        Ok(out)
    }
}

impl FileSystem for UdfFs {
    fn kind(&self) -> &'static str {
        "UDF"
    }

    fn label(&self) -> String {
        self.label.clone()
    }

    fn read_only(&self) -> bool {
        true
    }

    fn space(&self) -> (u64, u64) {
        (u64::from(self.part_len) * u64::from(self.block_size), 0)
    }

    fn sync(&mut self) -> Result<()> {
        Ok(())
    }

    fn write_back(&mut self) -> Result<()> {
        Ok(())
    }

    fn trim(&mut self, _keep: usize) -> u64 {
        0
    }

    fn node(&mut self, id: NodeId) -> Result<Node> {
        let n = self.get_node(id)?;
        Ok(Node {
            kind: if n.is_dir { Kind::Dir } else { Kind::File },
            flags: 0,
            mode: if n.is_dir { 0o555 } else { 0o444 },
            parent: n.parent,
            size: n.size,
            created: 0,
            modified: 0,
            extents: [justfs::Extent { start: 0, len: 0 }; 11],
            extent_count: 0,
            indirect: 0,
        })
    }

    fn read_dir(&mut self, dir: NodeId) -> Result<Vec<DirEntry>> {
        self.read_dir_entries(dir)
    }

    fn find(&mut self, dir: NodeId, name: &str) -> Result<NodeId> {
        let entries = self.read_dir_entries(dir)?;
        entries
            .into_iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            .map(|e| e.node)
            .ok_or(Error::NotFound)
    }

    fn lookup(&mut self, path: &str) -> Result<NodeId> {
        let mut cur = ROOT;
        for part in path.split('/').filter(|p| !p.is_empty() && *p != ".") {
            cur = self.find(cur, part)?;
        }
        Ok(cur)
    }

    fn read(&mut self, id: NodeId, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let n = self.get_node(id)?;
        if n.is_dir {
            return Err(Error::IsDir);
        }
        let (size, _, loc) = self.parse_entry(n.icb_block)?;
        self.read_loc(&loc, size, offset, buf)
    }

    fn create(&mut self, _: NodeId, _: &str, _: Kind) -> Result<NodeId> {
        Err(Error::ReadOnly)
    }
    fn write(&mut self, _: NodeId, _: u64, _: &[u8]) -> Result<usize> {
        Err(Error::ReadOnly)
    }
    fn truncate(&mut self, _: NodeId, _: u64) -> Result<()> {
        Err(Error::ReadOnly)
    }
    fn remove(&mut self, _: NodeId, _: &str) -> Result<()> {
        Err(Error::ReadOnly)
    }
    fn rename(&mut self, _: NodeId, _: &str, _: NodeId, _: &str) -> Result<()> {
        Err(Error::ReadOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use justfs::MemDisk;

    fn seal_tag(buf: &mut [u8], tid: u16, loc: u32) {
        buf[0..2].copy_from_slice(&tid.to_le_bytes());
        buf[2..4].copy_from_slice(&2u16.to_le_bytes());
        buf[12..16].copy_from_slice(&loc.to_le_bytes());
        let mut sum = 0u8;
        for (i, &b) in buf[..16].iter().enumerate() {
            if i != 4 {
                sum = sum.wrapping_add(b);
            }
        }
        buf[4] = sum;
    }

    fn write_dstring(dst: &mut [u8], s: &str) {
        dst[0] = 8;
        dst[1..1 + s.len()].copy_from_slice(s.as_bytes());
        *dst.last_mut().unwrap() = (1 + s.len()) as u8;
    }

    fn make_fid(name: &str, icb: u32, is_dir: bool) -> Vec<u8> {
        let comp_len = 1 + name.len();
        let total = (38 + comp_len + 3) & !3;
        let mut b = vec![0u8; total];
        b[16..18].copy_from_slice(&1u16.to_le_bytes());
        b[18] = if is_dir { 0x02 } else { 0x00 };
        b[19] = comp_len as u8;
        b[20..24].copy_from_slice(&2048u32.to_le_bytes());
        b[24..28].copy_from_slice(&icb.to_le_bytes());
        b[38] = 8;
        b[39..39 + name.len()].copy_from_slice(name.as_bytes());
        seal_tag(&mut b, TAG_FID, 0);
        b
    }

    fn make_efe_inline(icb: u32, file_type: u8, payload: &[u8]) -> [u8; 2048] {
        let mut b = [0u8; 2048];
        b[27] = file_type;
        b[34..36].copy_from_slice(&3u16.to_le_bytes()); // inline ad
        b[56..64].copy_from_slice(&(payload.len() as u64).to_le_bytes());
        b[212..216].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        b[216..216 + payload.len()].copy_from_slice(payload);
        seal_tag(&mut b, TAG_EFE, icb);
        b
    }

    fn make_fe_short_ad(icb: u32, file_type: u8, size: u64, data_blk: u32, data_len: u32) -> [u8; 2048] {
        let mut b = [0u8; 2048];
        b[27] = file_type;
        b[34..36].copy_from_slice(&0u16.to_le_bytes()); // short_ad
        b[56..64].copy_from_slice(&size.to_le_bytes());
        b[172..176].copy_from_slice(&8u32.to_le_bytes());
        b[176..180].copy_from_slice(&data_len.to_le_bytes());
        b[180..184].copy_from_slice(&data_blk.to_le_bytes());
        seal_tag(&mut b, TAG_FE, icb);
        b
    }

    #[test]
    fn mounts_and_reads_synthetic_udf_disc() {
        // 300 sectors of 2048 B = 600 KiB = 150 blocks of 4096 B.
        let mut disk = MemDisk::new(150);
        let write_sec = |d: &mut MemDisk, sec: usize, data: &[u8]| {
            let off = sec * 2048;
            d.data[off..off + data.len()].copy_from_slice(data);
        };

        // VRS at sectors 16, 17, 18
        let mut vrs = [0u8; 2048];
        vrs[1..6].copy_from_slice(b"BEA01");
        write_sec(&mut disk, 16, &vrs);
        vrs[1..6].copy_from_slice(b"NSR03");
        write_sec(&mut disk, 17, &vrs);
        vrs[1..6].copy_from_slice(b"TEA01");
        write_sec(&mut disk, 18, &vrs);

        // AVDP at sector 256 pointing MVDS at sector 32 (4 sectors)
        let mut avdp = [0u8; 2048];
        avdp[16..20].copy_from_slice(&(4 * 2048u32).to_le_bytes());
        avdp[20..24].copy_from_slice(&32u32.to_le_bytes());
        seal_tag(&mut avdp, TAG_AVDP, 256);
        write_sec(&mut disk, 256, &avdp);

        // MVDS: PVD (32), PD (33), LVD (34), TD (35)
        let mut pvd = [0u8; 2048];
        write_dstring(&mut pvd[24..56], "BLURAY_TEST");
        seal_tag(&mut pvd, TAG_PVD, 32);
        write_sec(&mut disk, 32, &pvd);

        let part_start = 260u32;
        let mut pd = [0u8; 2048];
        pd[188..192].copy_from_slice(&part_start.to_le_bytes());
        pd[192..196].copy_from_slice(&32u32.to_le_bytes());
        seal_tag(&mut pd, TAG_PD, 33);
        write_sec(&mut disk, 33, &pd);

        let mut lvd = [0u8; 2048];
        lvd[212..216].copy_from_slice(&2048u32.to_le_bytes());
        lvd[248..252].copy_from_slice(&2048u32.to_le_bytes()); // FSD len
        lvd[252..256].copy_from_slice(&0u32.to_le_bytes()); // FSD at partition block 0
        seal_tag(&mut lvd, TAG_LVD, 34);
        write_sec(&mut disk, 34, &lvd);

        let mut td = [0u8; 2048];
        seal_tag(&mut td, TAG_TD, 35);
        write_sec(&mut disk, 35, &td);

        // Partition block 0 (sector 260): FSD -> root ICB at block 1
        let mut fsd = [0u8; 2048];
        fsd[400..404].copy_from_slice(&2048u32.to_le_bytes());
        fsd[404..408].copy_from_slice(&1u32.to_le_bytes());
        seal_tag(&mut fsd, TAG_FSD, 0);
        write_sec(&mut disk, 260, &fsd);

        // Root dir (block 1, inline FIDs): BDMV/ (block 2), README.TXT (block 3), EMPTY.BIN (block 5)
        let mut root_fids = Vec::new();
        root_fids.extend_from_slice(&make_fid("BDMV", 2, true));
        root_fids.extend_from_slice(&make_fid("README.TXT", 3, false));
        root_fids.extend_from_slice(&make_fid("EMPTY.BIN", 5, false));
        write_sec(&mut disk, 261, &make_efe_inline(1, FT_DIR, &root_fids));

        // BDMV subdir (block 2, inline FIDs): INDEX.BDMV (block 6)
        let bdmv_fids = make_fid("INDEX.BDMV", 6, false);
        write_sec(&mut disk, 262, &make_efe_inline(2, FT_DIR, &bdmv_fids));

        // README.TXT (block 3, short_ad pointing to block 4)
        let msg = b"Hello from UDF Blu-ray!";
        write_sec(&mut disk, 263, &make_fe_short_ad(3, FT_FILE, msg.len() as u64, 4, msg.len() as u32));
        write_sec(&mut disk, 264, msg);

        // EMPTY.BIN (block 5, inline empty)
        write_sec(&mut disk, 265, &make_efe_inline(5, FT_FILE, b""));

        // INDEX.BDMV (block 6, inline data)
        write_sec(&mut disk, 266, &make_efe_inline(6, FT_FILE, b"INDX0200"));

        let mut fs = UdfFs::mount(Box::new(disk)).expect("UDF mount");
        assert_eq!(fs.kind(), "UDF");
        assert_eq!(fs.label(), "BLURAY_TEST");
        assert!(fs.read_only());

        let entries = fs.read_dir(ROOT).expect("root list");
        assert_eq!(entries.len(), 3);

        let readme = fs.find(ROOT, "readme.txt").expect("find README.TXT");
        let mut buf = [0u8; 64];
        let n = fs.read(readme, 0, &mut buf).expect("read README.TXT");
        assert_eq!(&buf[..n], msg);

        let empty = fs.find(ROOT, "EMPTY.BIN").expect("find EMPTY.BIN");
        assert_eq!(fs.read(empty, 0, &mut buf).expect("read empty"), 0);

        let idx = fs.lookup("BDMV/INDEX.BDMV").expect("lookup BDMV/INDEX.BDMV");
        let n = fs.read(idx, 0, &mut buf).expect("read INDEX.BDMV");
        assert_eq!(&buf[..n], b"INDX0200");
    }

    #[test]
    fn extents_never_written_or_continued() {
        let ad = |kind: u32, len: u32| [(kind << 30 | len).to_le_bytes(), 7u32.to_le_bytes()].concat();
        assert_eq!(extent(&ad(0, 100)).unwrap(), Some((7, 100)));
        assert_eq!(extent(&ad(1, 100)).unwrap(), Some((HOLE, 100)));
        assert_eq!(extent(&ad(2, 100)).unwrap(), Some((HOLE, 100)));
        assert_eq!(extent(&ad(0, 0)).unwrap(), None);
        assert!(extent(&ad(3, 100)).is_err());
    }
}

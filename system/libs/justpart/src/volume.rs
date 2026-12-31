//! What file system a partition holds, for the installer's words: the ones
//! of other systems, which justOS does not read and leaves alone. Only the
//! marks that tell them apart are looked at.

use alloc::vec;

/// A file system (or a container of one) that justOS does not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foreign {
    Apfs,
    HfsPlus,
    Btrfs,
    Xfs,
    F2fs,
    /// Linux's encryption: what is inside cannot be told.
    Luks,
    /// Linux's logical volumes.
    Lvm,
    Ufs,
    Zfs,
    /// TempleOS's.
    RedSea,
}

impl Foreign {
    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            Foreign::Apfs => "APFS",
            Foreign::HfsPlus => "HFS+",
            Foreign::Btrfs => "btrfs",
            Foreign::Xfs => "XFS",
            Foreign::F2fs => "F2FS",
            Foreign::Luks => "LUKS",
            Foreign::Lvm => "LVM",
            Foreign::Ufs => "UFS",
            Foreign::Zfs => "ZFS",
            Foreign::RedSea => "RedSea",
        }
    }
}

/// The uberblocks of a ZFS label: 128 of 1 KiB, from 128 KiB on.
const ZFS_FIRST: u64 = 128 << 10;
const ZFS_LEN: usize = 128 << 10;

/// The foreign file system of a partition, if it has one. `read(at, buf)`
/// reads the bytes from `at` on, both multiples of 4096; false past the end
/// or if the disk does not answer.
pub fn foreign(mut read: impl FnMut(u64, &mut [u8]) -> bool) -> Option<Foreign> {
    let mut b = vec![0u8; 4096];
    if !read(0, &mut b) {
        return None;
    }
    let at = |o: usize, mark: &[u8]| b[o..].starts_with(mark);
    if at(0, b"LUKS\xBA\xBE") {
        return Some(Foreign::Luks);
    }
    // LVM's label is in one of the first four sectors of 512 bytes.
    if (0..4).any(|s| at(s * 512, b"LABELONE") && at(s * 512 + 24, b"LVM2 001")) {
        return Some(Foreign::Lvm);
    }
    if at(0, b"XFSB") {
        return Some(Foreign::Xfs);
    }
    if at(32, b"NXSB") {
        return Some(Foreign::Apfs);
    }
    if at(1024, b"H+\x00\x04") || at(1024, b"HX\x00\x05") {
        return Some(Foreign::HfsPlus);
    }
    if at(1024, &0xF2F5_2010u32.to_le_bytes()) {
        return Some(Foreign::F2fs);
    }
    // TempleOS's boot sector: its partition type, where a FAT has a name.
    if at(3, &[0x88, 0, 0, 0, 0]) && at(510, &[0x55, 0xAA]) {
        return Some(Foreign::RedSea);
    }
    // UFS2's superblock at 64 KiB, UFS1's at 8 KiB; btrfs's at 64 KiB.
    if read(64 << 10, &mut b) {
        if b[0x40..].starts_with(b"_BHRfS_M") {
            return Some(Foreign::Btrfs);
        }
        if b[1372..].starts_with(&0x1954_0119u32.to_le_bytes()) {
            return Some(Foreign::Ufs);
        }
    }
    if read(8 << 10, &mut b) && b[1372..].starts_with(&0x0001_1954u32.to_le_bytes()) {
        return Some(Foreign::Ufs);
    }
    let mut ring = vec![0u8; ZFS_LEN];
    if read(ZFS_FIRST, &mut ring) {
        // Written in the computer's own order, so either.
        let magic = 0x00BA_B10Cu64;
        if ring.as_chunks::<1024>().0.iter().any(|u| u[..8] == magic.to_le_bytes() || u[..8] == magic.to_be_bytes()) {
            return Some(Foreign::Zfs);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a partition of 512 KiB with `marks` in it is.
    fn with(marks: &[(usize, &[u8])]) -> Option<Foreign> {
        let mut d = vec![0u8; 512 << 10];
        for (at, mark) in marks {
            d[*at..*at + mark.len()].copy_from_slice(mark);
        }
        foreign(|at, buf| {
            assert!(at % 4096 == 0 && buf.len() % 4096 == 0);
            let Some(from) = d.get(at as usize..at as usize + buf.len()) else { return false };
            buf.copy_from_slice(from);
            true
        })
    }

    #[test]
    fn each_is_told_by_its_mark() {
        assert_eq!(with(&[(32, b"NXSB")]), Some(Foreign::Apfs));
        assert_eq!(with(&[(1024, b"H+\x00\x04")]), Some(Foreign::HfsPlus));
        assert_eq!(with(&[(0x1_0040, b"_BHRfS_M")]), Some(Foreign::Btrfs));
        assert_eq!(with(&[(0, b"XFSB")]), Some(Foreign::Xfs));
        assert_eq!(with(&[(1024, &[0x10, 0x20, 0xF5, 0xF2])]), Some(Foreign::F2fs));
        assert_eq!(with(&[(0, b"LUKS\xBA\xBE\x00\x02")]), Some(Foreign::Luks));
        assert_eq!(with(&[(512, b"LABELONE"), (536, b"LVM2 001")]), Some(Foreign::Lvm));
        assert_eq!(with(&[(65536 + 1372, &[0x19, 0x01, 0x54, 0x19])]), Some(Foreign::Ufs));
        assert_eq!(with(&[(8192 + 1372, &[0x54, 0x19, 0x01, 0x00])]), Some(Foreign::Ufs));
        assert_eq!(with(&[((128 << 10) + 37 * 1024, &[0x0C, 0xB1, 0xBA, 0, 0, 0, 0, 0])]), Some(Foreign::Zfs));
        assert_eq!(with(&[(0, &[0xEB, 0x1E, 0x90, 0x88]), (510, &[0x55, 0xAA])]), Some(Foreign::RedSea));
    }

    #[test]
    fn others_are_not() {
        assert_eq!(with(&[]), None);
        // An NTFS and a FAT boot sector, an ext4 superblock.
        assert_eq!(with(&[(0, b"\xEB\x52\x90NTFS    "), (510, &[0x55, 0xAA])]), None);
        assert_eq!(with(&[(0, b"\xEB\x3C\x90MSDOS5.0"), (510, &[0x55, 0xAA])]), None);
        assert_eq!(with(&[(1024 + 0x38, &[0x53, 0xEF])]), None);
        // A mark where it does not belong.
        assert_eq!(with(&[(512, b"XFSB")]), None);
        // A partition smaller than the places looked at, and no answer.
        assert_eq!(foreign(|at, _| at == 0), None);
        assert_eq!(foreign(|_, _| false), None);
    }
}

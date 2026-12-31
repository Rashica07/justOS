//! ext2, ext3 and ext4, the file systems of Linux disks: the superblock and
//! the block group descriptors (also with `meta_bg` and 64-bit numbers),
//! inodes, their data by extents or by the older block maps, folders,
//! symbolic links.
//!
//! Only reading. The journal is not replayed: on a disk that Linux did not
//! close properly, the newest changes may be missing. Folders encrypted by
//! Linux are listed with their scrambled names refused.
//!
//! Everything read comes from a disk that may be damaged or made on purpose:
//! no number from it is trusted as an index or a size.

#![no_std]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use justfs::{read_bytes, BlockDevice, DirEntry, Error, Extent, FileSystem, Kind, Node, NodeId, Result, DIRECT_EXTENTS, ROOT};

/// Where the superblock is, in bytes.
const SUPER_AT: usize = 1024;
const MAGIC: u16 = 0xEF53;
/// The inode of the root folder (the node [`ROOT`] here, and the other way round).
const ROOT_INODE: u32 = 2;

const INCOMPAT_FILETYPE: u32 = 0x2;
const INCOMPAT_RECOVER: u32 = 0x4;
const INCOMPAT_META_BG: u32 = 0x10;
const INCOMPAT_EXTENTS: u32 = 0x40;
const INCOMPAT_64BIT: u32 = 0x80;
/// What may be set without changing how a file is found and read: the above
/// and mmp, flex_bg, ea_inode, csum_seed, largedir, encrypt, casefold.
const INCOMPAT_KNOWN: u32 = INCOMPAT_FILETYPE
    | INCOMPAT_RECOVER
    | INCOMPAT_META_BG
    | INCOMPAT_EXTENTS
    | INCOMPAT_64BIT
    | 0x100
    | 0x200
    | 0x400
    | 0x2000
    | 0x4000
    | 0x10000
    | 0x20000;
const RO_COMPAT_SPARSE_SUPER: u32 = 0x1;

const FLAG_ENCRYPTED: u32 = 0x800;
const FLAG_EXTENTS: u32 = 0x8_0000;
const FLAG_INLINE_DATA: u32 = 0x1000_0000;

const S_IFMT: u16 = 0xF000;
const S_IFDIR: u16 = 0x4000;
const S_IFREG: u16 = 0x8000;
const S_IFLNK: u16 = 0xA000;

const EXTENT_MAGIC: u16 = 0xF30A;
/// The deepest extent tree ext4 makes.
const MAX_DEPTH: u16 = 5;
/// The largest folder read (names of a million files fit).
const MAX_DIR: u64 = 64 << 20;
/// Seconds from 1970 to 2000, where justOS's time starts.
const EPOCH_2000: u64 = 946_684_800;

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Whether these first 4 KiB of a volume start an ext2, ext3 or ext4.
pub fn probe(block0: &[u8]) -> bool {
    block0.len() >= SUPER_AT + 1024 && le16(block0, SUPER_AT + 0x38) == MAGIC && le32(block0, SUPER_AT + 0x18) <= 6
}

/// What the superblock says, checked.
#[derive(Clone, Debug)]
struct Geo {
    block_size: u64,
    blocks: u64,
    first_data_block: u64,
    blocks_per_group: u64,
    inodes: u32,
    inodes_per_group: u32,
    inode_size: u64,
    desc_size: u64,
    incompat: u32,
    sparse_super: bool,
    first_meta_bg: u64,
    free_blocks: u64,
    label: String,
}

impl Geo {
    fn parse(s: &[u8]) -> Result<Geo> {
        let log = le32(s, 0x18);
        let incompat = le32(s, 0x60);
        if le16(s, 0x38) != MAGIC || log > 6 {
            return Err(Error::Corrupt);
        }
        // A feature not known here may change what the bytes mean.
        if incompat & !INCOMPAT_KNOWN != 0 {
            return Err(Error::Corrupt);
        }
        let wide = incompat & INCOMPAT_64BIT != 0;
        let high = |at: usize| if wide { (le32(s, at) as u64) << 32 } else { 0 };
        let block_size = 1024u64 << log;
        let dynamic = le32(s, 0x4C) != 0;
        let inode_size = if dynamic { le16(s, 0x58) as u64 } else { 128 };
        let desc_size = if wide { (le16(s, 0xFE) as u64).max(32) } else { 32 };
        let label = &s[0x78..0x88];
        let label = &label[..label.iter().position(|&b| b == 0).unwrap_or(16)];
        let g = Geo {
            block_size,
            blocks: le32(s, 4) as u64 | high(0x150),
            first_data_block: le32(s, 0x14) as u64,
            blocks_per_group: le32(s, 0x20) as u64,
            inodes: le32(s, 0),
            inodes_per_group: le32(s, 0x28),
            inode_size,
            desc_size,
            incompat,
            sparse_super: le32(s, 0x64) & RO_COMPAT_SPARSE_SUPER != 0,
            first_meta_bg: le32(s, 0x104) as u64,
            free_blocks: le32(s, 0x0C) as u64 | high(0x158),
            label: String::from_utf8_lossy(label).into_owned(),
        };
        if g.blocks_per_group == 0
            || g.inodes_per_group == 0
            || g.blocks <= g.first_data_block
            || g.blocks.checked_mul(block_size).is_none()
            || !(128..=block_size).contains(&g.inode_size)
            || g.desc_size > block_size
        {
            return Err(Error::Corrupt);
        }
        Ok(g)
    }

    /// Whether block group `group` starts with a copy of the superblock.
    fn has_super(&self, group: u64) -> bool {
        let power_of = |base: u64| {
            let mut n = base;
            while n < group {
                n = n.saturating_mul(base);
            }
            n == group
        };
        !self.sparse_super || group <= 1 || power_of(3) || power_of(5) || power_of(7)
    }

    /// The block that holds the descriptor of `group`, and where in it.
    fn descriptor(&self, group: u64) -> (u64, u64) {
        let per = self.block_size / self.desc_size;
        let (table, at) = (group / per, group % per * self.desc_size);
        if self.incompat & INCOMPAT_META_BG == 0 || table < self.first_meta_bg {
            (self.first_data_block + 1 + table, at)
        } else {
            // With meta_bg each run of `per` groups keeps its own
            // descriptors at the start of its first group.
            let first = table * per;
            (first.saturating_mul(self.blocks_per_group).saturating_add(self.first_data_block + self.has_super(first) as u64), at)
        }
    }
}

#[derive(Clone, Copy)]
struct Inode {
    mode: u16,
    flags: u32,
    size: u64,
    created: u64,
    modified: u64,
    /// The 60 bytes that map the data, or hold a short link's target.
    map: [u8; 60],
}

pub struct ExtFs<D: BlockDevice> {
    dev: D,
    geo: Geo,
    /// The folder each node was found in (inodes do not say).
    parents: BTreeMap<NodeId, NodeId>,
}

/// Inode numbers and nodes are the same, except that the root folder is
/// [`ROOT`]: inode 1 (the bad blocks) takes the root's number.
fn swap_root(n: u32) -> u32 {
    match n {
        ROOT_INODE => ROOT,
        ROOT => ROOT_INODE,
        _ => n,
    }
}

impl<D: BlockDevice> ExtFs<D> {
    pub fn mount(mut dev: D) -> Result<ExtFs<D>> {
        let mut s = [0u8; 1024];
        read_bytes(&mut dev, SUPER_AT as u64, &mut s)?;
        let geo = Geo::parse(&s)?;
        if geo.blocks * geo.block_size > dev.block_count().saturating_mul(justfs::BLOCK_SIZE as u64) {
            return Err(Error::Corrupt);
        }
        let mut fs = ExtFs { dev, geo, parents: BTreeMap::new() };
        if fs.inode(ROOT)?.mode & S_IFMT != S_IFDIR {
            return Err(Error::Corrupt);
        }
        Ok(fs)
    }

    /// The disk was not closed properly: its journal holds changes not read here.
    pub fn needs_recovery(&self) -> bool {
        self.geo.incompat & INCOMPAT_RECOVER != 0
    }

    /// Reads `buf` at byte `at` of block `block`.
    fn read_in_block(&mut self, block: u64, at: u64, buf: &mut [u8]) -> Result<()> {
        if block >= self.geo.blocks {
            return Err(Error::Corrupt);
        }
        read_bytes(&mut self.dev, block * self.geo.block_size + at, buf)
    }

    fn block(&mut self, block: u64) -> Result<Vec<u8>> {
        let mut b = vec![0u8; self.geo.block_size as usize];
        self.read_in_block(block, 0, &mut b)?;
        Ok(b)
    }

    fn inode(&mut self, node: NodeId) -> Result<Inode> {
        let n = swap_root(node);
        if n == 0 || n > self.geo.inodes {
            return Err(Error::NotFound);
        }
        let group = ((n - 1) / self.geo.inodes_per_group) as u64;
        let index = ((n - 1) % self.geo.inodes_per_group) as u64;
        let (desc_block, desc_at) = self.geo.descriptor(group);
        let mut desc = [0u8; 64];
        let len = (self.geo.desc_size as usize).min(64);
        self.read_in_block(desc_block, desc_at, &mut desc[..len])?;
        let mut table = le32(&desc, 8) as u64;
        if len >= 64 {
            table |= (le32(&desc, 0x28) as u64) << 32;
        }
        let at = index * self.geo.inode_size;
        let block = table.saturating_add(at / self.geo.block_size);
        let mut raw = [0u8; 160];
        let len = (self.geo.inode_size as usize).min(raw.len());
        self.read_in_block(block, at % self.geo.block_size, &mut raw[..len])?;
        let mode = le16(&raw, 0);
        // The high half of the size: files only (folders use it for other things).
        let high = if mode & S_IFMT == S_IFREG { (le32(&raw, 0x6C) as u64) << 32 } else { 0 };
        let since_2000 = |t: u32| (t as u64).saturating_sub(EPOCH_2000);
        let modified = since_2000(le32(&raw, 0x10));
        // The creation time is past the first 128 bytes, when the inode says so.
        let created = if len >= 0x94 && le16(&raw, 0x80) >= 0x14 { since_2000(le32(&raw, 0x90)) } else { modified };
        let mut map = [0u8; 60];
        map.copy_from_slice(&raw[0x28..0x28 + 60]);
        Ok(Inode { mode, flags: le32(&raw, 0x20), size: le32(&raw, 4) as u64 | high, created, modified, map })
    }

    /// Where block `index` of a file is, and how many follow it in a row:
    /// (None, n) for n blocks that are a hole and read as zeros.
    fn find_block(&mut self, inode: &Inode, index: u64) -> Result<(Option<u64>, u64)> {
        if inode.flags & FLAG_EXTENTS != 0 {
            self.find_extent(inode, index)
        } else {
            Ok((self.find_mapped(inode, index)?, 1))
        }
    }

    fn find_extent(&mut self, inode: &Inode, index: u64) -> Result<(Option<u64>, u64)> {
        let mut node = inode.map.to_vec();
        let mut depth_left = MAX_DEPTH + 1;
        // The first block not covered by the branch taken: a hole ends there.
        let mut limit = 1u64 << 32;
        loop {
            let entries = le16(&node, 2) as usize;
            let depth = le16(&node, 6);
            if le16(&node, 0) != EXTENT_MAGIC || 12 + entries * 12 > node.len() || depth >= depth_left {
                return Err(Error::Corrupt);
            }
            depth_left = depth;
            // The last entry that starts at or before the block.
            let mut found = None;
            for i in 0..entries {
                let at = 12 + i * 12;
                let first = le32(&node, at) as u64;
                if first > index {
                    limit = limit.min(first);
                    break;
                }
                found = Some(at);
            }
            let Some(at) = found else {
                return Ok((None, limit.saturating_sub(index).max(1)));
            };
            let first = le32(&node, at) as u64;
            if depth == 0 {
                let len = le16(&node, at + 4) as u64;
                // Past 32768: reserved but never written, so zeros.
                let (len, written) = if len > 32768 { (len - 32768, false) } else { (len, true) };
                let into = index - first;
                if into >= len {
                    return Ok((None, limit.saturating_sub(index).max(1)));
                }
                let start = le32(&node, at + 8) as u64 | (le16(&node, at + 6) as u64) << 32;
                return Ok((written.then(|| start + into), len - into));
            }
            let child = le32(&node, at + 4) as u64 | (le16(&node, at + 8) as u64) << 32;
            node = self.block(child)?;
        }
    }

    /// The block maps of ext2 and ext3: 12 blocks in the inode, then one,
    /// two and three levels of tables.
    fn find_mapped(&mut self, inode: &Inode, index: u64) -> Result<Option<u64>> {
        let per = self.geo.block_size / 4;
        let mut index = index;
        let (slot, levels) = if index < 12 {
            (index, 0)
        } else {
            index -= 12;
            if index < per {
                (12, 1)
            } else if index - per < per * per {
                index -= per;
                (13, 2)
            } else {
                index -= per + per * per;
                if index >= per * per * per {
                    return Err(Error::Corrupt);
                }
                (14, 3)
            }
        };
        let mut block = le32(&inode.map, slot as usize * 4) as u64;
        for level in (0..levels).rev() {
            if block == 0 {
                break;
            }
            let mut b = [0u8; 4];
            self.read_in_block(block, (index / per.pow(level) % per) * 4, &mut b)?;
            block = u32::from_le_bytes(b) as u64;
        }
        Ok((block != 0).then_some(block))
    }

    /// Fills `buf` from byte `offset` of a file; the caller keeps within its size.
    fn read_data(&mut self, inode: &Inode, offset: u64, buf: &mut [u8]) -> Result<()> {
        if inode.flags & (FLAG_ENCRYPTED | FLAG_INLINE_DATA) != 0 {
            return Err(Error::Corrupt);
        }
        let bs = self.geo.block_size;
        let mut done = 0;
        while done < buf.len() {
            let at = offset + done as u64;
            let (block, run) = self.find_block(inode, at / bs)?;
            let n = run.saturating_mul(bs).saturating_sub(at % bs).min((buf.len() - done) as u64) as usize;
            let part = &mut buf[done..done + n];
            match block {
                Some(b) => {
                    if b.checked_add((at % bs + n as u64).div_ceil(bs)).is_none_or(|end| end > self.geo.blocks) {
                        return Err(Error::Corrupt);
                    }
                    read_bytes(&mut self.dev, b * bs + at % bs, part)?;
                }
                None => part.fill(0),
            }
            done += n;
        }
        Ok(())
    }

    /// Every entry of a folder: (inode, name), without "." and "..".
    fn entries(&mut self, dir: NodeId) -> Result<Vec<(u32, String)>> {
        let inode = self.inode(dir)?;
        if inode.mode & S_IFMT != S_IFDIR {
            return Err(Error::NotDir);
        }
        if inode.size > MAX_DIR {
            return Err(Error::Corrupt);
        }
        let mut data = vec![0u8; inode.size as usize];
        self.read_data(&inode, 0, &mut data)?;
        let typed = self.geo.incompat & INCOMPAT_FILETYPE != 0;
        let mut out = Vec::new();
        // Entries do not cross blocks. The index blocks of large folders
        // look like empty entries, so reading them all in order works.
        for block in data.chunks(self.geo.block_size as usize) {
            let mut at = 0;
            while at + 8 <= block.len() {
                let n = le32(block, at);
                let rec = le16(block, at + 4) as usize;
                // 65535 and 0 stand for a whole 64 KiB block.
                let rec = if (rec == 0 || rec == 65535) && block.len() == 65536 { block.len() } else { rec };
                let len = if typed { block[at + 6] as usize } else { le16(block, at + 6) as usize };
                if rec < 8 || rec % 4 != 0 || at + rec > block.len() {
                    return Err(Error::Corrupt);
                }
                if n != 0 && 8 + len <= rec {
                    let name = &block[at + 8..at + 8 + len];
                    if name != b"." && name != b".." && !name.is_empty() && !name.contains(&b'/') && !name.contains(&0) {
                        out.push((n, String::from_utf8_lossy(name).into_owned()));
                    }
                }
                at += rec;
            }
        }
        Ok(out)
    }

    fn kind_of(mode: u16) -> Kind {
        match mode & S_IFMT {
            S_IFDIR => Kind::Dir,
            S_IFLNK => Kind::Link,
            _ => Kind::File,
        }
    }
}

impl<D: BlockDevice> FileSystem for ExtFs<D> {
    fn kind(&self) -> &'static str {
        if self.geo.incompat & INCOMPAT_EXTENTS != 0 {
            "ext4"
        } else {
            "ext2"
        }
    }

    fn label(&self) -> String {
        self.geo.label.clone()
    }

    fn read_only(&self) -> bool {
        true
    }

    fn space(&self) -> (u64, u64) {
        let total = self.geo.blocks * self.geo.block_size;
        (total, self.geo.free_blocks.saturating_mul(self.geo.block_size).min(total))
    }

    fn sync(&mut self) -> Result<()> {
        Ok(())
    }

    fn write_back(&mut self) -> Result<()> {
        Ok(())
    }

    fn trim(&mut self, keep: usize) -> u64 {
        self.dev.trim(keep)
    }

    fn node(&mut self, id: NodeId) -> Result<Node> {
        let inode = self.inode(id)?;
        let parent = self.parents.get(&id).copied().unwrap_or(ROOT);
        let kind = Self::kind_of(inode.mode);
        // Pipes, sockets and devices have no contents to show.
        let size = if matches!(inode.mode & S_IFMT, S_IFDIR | S_IFREG | S_IFLNK) { inode.size } else { 0 };
        Ok(Node {
            kind,
            flags: justfs::FLAG_READONLY,
            mode: justfs::MODE_SET | (inode.mode & 0xFFF),
            parent,
            size,
            created: inode.created,
            modified: inode.modified,
            extents: [Extent::default(); DIRECT_EXTENTS],
            extent_count: 0,
            indirect: 0,
        })
    }

    fn read(&mut self, id: NodeId, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let inode = self.inode(id)?;
        if inode.mode & S_IFMT == S_IFDIR {
            return Err(Error::IsDir);
        }
        if inode.mode & S_IFMT != S_IFREG || offset >= inode.size {
            return Ok(0);
        }
        let n = (inode.size - offset).min(buf.len() as u64) as usize;
        self.read_data(&inode, offset, &mut buf[..n])?;
        Ok(n)
    }

    fn write(&mut self, _id: NodeId, _offset: u64, _data: &[u8]) -> Result<usize> {
        Err(Error::ReadOnly)
    }

    fn truncate(&mut self, _id: NodeId, _size: u64) -> Result<()> {
        Err(Error::ReadOnly)
    }

    fn read_dir(&mut self, dir: NodeId) -> Result<Vec<DirEntry>> {
        let mut out = Vec::new();
        for (n, name) in self.entries(dir)? {
            let node = swap_root(n);
            // An entry that names a free or impossible inode is left out.
            let Ok(inode) = self.inode(node) else { continue };
            if inode.mode == 0 {
                continue;
            }
            self.parents.insert(node, dir);
            out.push(DirEntry { name, node, kind: Self::kind_of(inode.mode) });
        }
        Ok(out)
    }

    fn find(&mut self, dir: NodeId, name: &str) -> Result<NodeId> {
        let (n, _) = self.entries(dir)?.into_iter().find(|(_, x)| x == name).ok_or(Error::NotFound)?;
        let node = swap_root(n);
        self.parents.insert(node, dir);
        Ok(node)
    }

    fn create(&mut self, _dir: NodeId, _name: &str, _kind: Kind) -> Result<NodeId> {
        Err(Error::ReadOnly)
    }

    fn remove(&mut self, _dir: NodeId, _name: &str) -> Result<()> {
        Err(Error::ReadOnly)
    }

    fn rename(&mut self, _dir: NodeId, _name: &str, _new_dir: NodeId, _new_name: &str) -> Result<()> {
        Err(Error::ReadOnly)
    }

    fn read_link(&mut self, id: NodeId) -> Result<String> {
        let inode = self.inode(id)?;
        if inode.mode & S_IFMT != S_IFLNK {
            return Err(Error::InvalidName);
        }
        if inode.size == 0 || inode.size > 4096 {
            return Err(Error::Corrupt);
        }
        let mut target = vec![0u8; inode.size as usize];
        // A short target is in the inode itself, in place of the block map.
        if inode.size < 60 && inode.flags & (FLAG_EXTENTS | FLAG_ENCRYPTED) == 0 {
            target.copy_from_slice(&inode.map[..inode.size as usize]);
        } else {
            self.read_data(&inode, 0, &mut target)?;
        }
        String::from_utf8(target).map_err(|_| Error::Corrupt)
    }
}

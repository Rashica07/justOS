//! Read-only ISO 9660 (CD-ROM / DVD / Blu-ray) file system for justOS.
//!
//! Supports Primary Volume Descriptors (`CD001`), Joliet Supplementary Volume
//! Descriptors (UCS-2BE filenames when present), and standard `name;1` version
//! suffix stripping. Implements [`justfs::FileSystem`].

#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use justfs::{BlockDevice, DirEntry, Error, FileSystem, Kind, Node, NodeId, Result, BLOCK_SIZE, ROOT};

const ISO_SECTOR: usize = 2048;
const PVD_SECTOR: u64 = 16;
const ISO_MAGIC: &[u8; 5] = b"CD001";

#[derive(Clone)]
struct IsoNode {
    extent_lba: u32,
    size: u32,
    is_dir: bool,
    /// The folder it is in (the root: itself).
    parent: NodeId,
}

/// Mounted read-only ISO 9660 volume.
pub struct IsoFs {
    dev: Box<dyn BlockDevice + Send>,
    label: String,
    joliet: bool,
    total_blocks: u64,
    /// `ROOT` (1) is the root directory, and so is 0, which nobody asks for;
    /// every entry found gets a `NodeId` that stays its own.
    nodes: Vec<IsoNode>,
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

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn decode_iso_name(raw: &[u8], joliet: bool) -> String {
    let mut s = if joliet {
        let mut out = String::new();
        for pair in raw.chunks_exact(2) {
            let code = u16::from_be_bytes([pair[0], pair[1]]);
            if code == 0 {
                break;
            }
            if let Some(ch) = char::from_u32(code as u32) {
                out.push(ch);
            }
        }
        out
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };
    if let Some((base, _ver)) = s.rsplit_once(';') {
        s = String::from(base);
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

impl IsoFs {
    /// Probes sector 16 (`CD001`) and mounts an ISO 9660 volume.
    pub fn mount(mut dev: Box<dyn BlockDevice + Send>) -> Result<Self> {
        let mut sec = [0u8; ISO_SECTOR];
        let mut pvd_found = false;
        let mut label = String::new();
        let mut root_lba = 0u32;
        let mut root_size = 0u32;
        let mut total_sectors = 0u32;
        let mut joliet = false;

        for idx in 0..16u64 {
            read_bytes(&mut *dev, (PVD_SECTOR + idx) * ISO_SECTOR as u64, &mut sec)?;
            if &sec[1..6] != ISO_MAGIC {
                break;
            }
            let kind = sec[0];
            if kind == 255 {
                break;
            }
            if kind == 1 && !pvd_found {
                pvd_found = true;
                label = String::from(String::from_utf8_lossy(&sec[40..72]).trim_matches([' ', '\0']));
                total_sectors = le32(&sec[80..84]);
                root_lba = le32(&sec[158..162]);
                root_size = le32(&sec[166..170]);
            } else if kind == 2 && sec[88] == 0x25 && sec[89] == 0x2F && matches!(sec[90], 0x40 | 0x43 | 0x45) {
                // Joliet UCS-2BE Supplementary Volume Descriptor: prefer its directory tree.
                joliet = true;
                root_lba = le32(&sec[158..162]);
                root_size = le32(&sec[166..170]);
            }
        }
        if !pvd_found || root_lba == 0 || root_size == 0 {
            return Err(Error::Corrupt);
        }
        let total_blocks = (total_sectors as u64 * ISO_SECTOR as u64).div_ceil(BLOCK_SIZE as u64);
        Ok(Self {
            dev,
            label,
            joliet,
            total_blocks,
            nodes: vec![IsoNode { extent_lba: root_lba, size: root_size, is_dir: true, parent: ROOT }; 2],
        })
    }

    /// An empty file may share its first sector with the file after it: the
    /// size tells them apart.
    fn alloc_node(&mut self, node: IsoNode) -> NodeId {
        if let Some(pos) = self.nodes.iter().skip(1).position(|n| n.extent_lba == node.extent_lba && n.size == node.size && n.is_dir == node.is_dir) {
            return pos as NodeId + 1;
        }
        let id = self.nodes.len() as NodeId;
        self.nodes.push(node);
        id
    }

    fn get_node(&self, id: NodeId) -> Result<IsoNode> {
        self.nodes.get(id as usize).cloned().ok_or(Error::NotFound)
    }
}

impl FileSystem for IsoFs {
    fn kind(&self) -> &'static str {
        "ISO9660"
    }

    fn label(&self) -> String {
        self.label.clone()
    }

    fn read_only(&self) -> bool {
        true
    }

    fn space(&self) -> (u64, u64) {
        (self.total_blocks * BLOCK_SIZE as u64, 0)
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
            size: n.size as u64,
            mode: if n.is_dir { 0o555 } else { 0o444 },
            parent: n.parent,
            created: 0,
            modified: 0,
            flags: 0,
            extents: [justfs::Extent { start: 0, len: 0 }; 11],
            extent_count: 0,
            indirect: 0,
        })
    }

    fn read(&mut self, id: NodeId, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let n = self.get_node(id)?;
        if n.is_dir || offset >= n.size as u64 || buf.is_empty() {
            return Ok(0);
        }
        let avail = (n.size as u64 - offset) as usize;
        let len = buf.len().min(avail);
        let byte_off = n.extent_lba as u64 * ISO_SECTOR as u64 + offset;
        read_bytes(&mut *self.dev, byte_off, &mut buf[..len])?;
        Ok(len)
    }

    fn write(&mut self, _id: NodeId, _offset: u64, _data: &[u8]) -> Result<usize> {
        Err(Error::ReadOnly)
    }

    fn truncate(&mut self, _id: NodeId, _size: u64) -> Result<()> {
        Err(Error::ReadOnly)
    }

    fn read_dir(&mut self, dir: NodeId) -> Result<Vec<DirEntry>> {
        let n = self.get_node(dir)?;
        if !n.is_dir {
            return Err(Error::NotDir);
        }
        let size = (n.size as usize).min(4 * 1024 * 1024);
        let mut raw = vec![0u8; size];
        read_bytes(&mut *self.dev, n.extent_lba as u64 * ISO_SECTOR as u64, &mut raw)?;

        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos < raw.len() {
            let rec_len = raw[pos] as usize;
            if rec_len == 0 {
                // Directory records never cross a 2048-byte sector boundary.
                let next_sec = (pos / ISO_SECTOR + 1) * ISO_SECTOR;
                if next_sec >= raw.len() {
                    break;
                }
                pos = next_sec;
                continue;
            }
            if pos + rec_len > raw.len() || rec_len < 34 {
                break;
            }
            let rec = &raw[pos..pos + rec_len];
            let name_len = rec[32] as usize;
            if 33 + name_len <= rec_len {
                let raw_name = &rec[33..33 + name_len];
                // Skip `.` (`\x00`) and `..` (`\x01`).
                if !(name_len == 1 && (raw_name[0] == 0 || raw_name[0] == 1)) {
                    let is_dir = rec[25] & 2 != 0;
                    let extent_lba = le32(&rec[2..6]);
                    let data_size = le32(&rec[10..14]);
                    let name = decode_iso_name(raw_name, self.joliet);
                    if !name.is_empty() {
                        let node = self.alloc_node(IsoNode { extent_lba, size: data_size, is_dir, parent: dir });
                        out.push(DirEntry { name, node, kind: if is_dir { Kind::Dir } else { Kind::File } });
                    }
                }
            }
            pos += rec_len;
        }
        Ok(out)
    }

    fn find(&mut self, dir: NodeId, name: &str) -> Result<NodeId> {
        let entries = self.read_dir(dir)?;
        entries
            .into_iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            .map(|e| e.node)
            .ok_or(Error::NotFound)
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use justfs::MemDisk;

    #[test]
    fn mount_and_read_iso9660_file() {
        // 32 sectors = 64 KiB = 16 blocks of 4096 bytes.
        let mut disk = MemDisk::new(16);
        let pvd = 16 * ISO_SECTOR;
        disk.data[pvd] = 1;
        disk.data[pvd + 1..pvd + 6].copy_from_slice(b"CD001");
        disk.data[pvd + 6] = 1;
        disk.data[pvd + 40..pvd + 46].copy_from_slice(b"MYDISC");
        disk.data[pvd + 80..pvd + 84].copy_from_slice(&32u32.to_le_bytes());
        // Root dir record at LBA 18, size 2048.
        disk.data[pvd + 158..pvd + 162].copy_from_slice(&18u32.to_le_bytes());
        disk.data[pvd + 166..pvd + 170].copy_from_slice(&2048u32.to_le_bytes());

        // Terminator VD at sector 17.
        let term = 17 * ISO_SECTOR;
        disk.data[term] = 255;
        disk.data[term + 1..term + 6].copy_from_slice(b"CD001");

        // Root directory at sector 18: entry "HELLO.TXT;1" -> LBA 19, size 11.
        let dir = 18 * ISO_SECTOR;
        let name = b"HELLO.TXT;1";
        let rec_len = 33 + name.len() + (name.len() + 1) % 2;
        disk.data[dir] = rec_len as u8;
        disk.data[dir + 2..dir + 6].copy_from_slice(&19u32.to_le_bytes());
        disk.data[dir + 10..dir + 14].copy_from_slice(&11u32.to_le_bytes());
        disk.data[dir + 32] = name.len() as u8;
        disk.data[dir + 33..dir + 33 + name.len()].copy_from_slice(name);

        // File content at sector 19.
        let file = 19 * ISO_SECTOR;
        disk.data[file..file + 11].copy_from_slice(b"hello cdrom");

        let mut iso = IsoFs::mount(Box::new(disk)).expect("ISO9660 mount should succeed");
        assert_eq!(iso.label(), "MYDISC");
        assert!(iso.read_only());
        let id = iso.lookup("/hello.txt").expect("file should be found");
        let data = iso.read_all(id).expect("read_all should succeed");
        assert_eq!(data, b"hello cdrom");
        assert_eq!(iso.lookup("/").unwrap(), ROOT);
        assert_eq!(iso.node(id).unwrap().parent, ROOT);
    }
}

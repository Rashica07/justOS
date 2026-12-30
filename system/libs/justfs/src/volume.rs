//! What every file system justOS mounts can do: JustFS, and the file
//! systems of other computers (FAT and exFAT on USB sticks and SD cards,
//! NTFS on Windows disks) in their own crates. The kernel keeps a
//! `Box<dyn FileSystem>` for each volume and does not care which it is.
//!
//! Nodes are numbered ([`NodeId`]), the root is [`ROOT`]; a node is
//! described as a JustFS [`Node`] (a file system without extents leaves
//! them empty). Only `read_link`, `set_mode` and `symlink` have no meaning
//! everywhere: they have defaults, as have the path helpers.

use crate::{BlockDevice, DirEntry, Error, Kind, Node, NodeId, Result, BLOCK_SIZE, MAX_LINKS, ROOT};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub trait FileSystem {
    /// "JustFS", "FAT32", "exFAT", "NTFS"...
    fn kind(&self) -> &'static str;
    /// The volume's name, as its owner gave it ("" for none).
    fn label(&self) -> String;
    fn read_only(&self) -> bool;
    /// Total and free bytes.
    fn space(&self) -> (u64, u64);
    /// Writes out everything and has the device make it durable.
    fn sync(&mut self) -> Result<()>;
    /// Hands everything to the device without waiting for it to be durable.
    fn write_back(&mut self) -> Result<()>;
    /// Tells the disk about the free blocks (TRIM): the bytes it was told
    /// about, None when the disk or the file system does not do that.
    fn discard_free(&mut self) -> Result<Option<u64>> {
        Ok(None)
    }
    /// Lets go of cached blocks (see [`BlockDevice::trim`]).
    fn trim(&mut self, keep: usize) -> u64;

    fn node(&mut self, id: NodeId) -> Result<Node>;
    fn read(&mut self, id: NodeId, offset: u64, buf: &mut [u8]) -> Result<usize>;
    fn write(&mut self, id: NodeId, offset: u64, data: &[u8]) -> Result<usize>;
    fn truncate(&mut self, id: NodeId, size: u64) -> Result<()>;
    fn read_dir(&mut self, dir: NodeId) -> Result<Vec<DirEntry>>;
    fn find(&mut self, dir: NodeId, name: &str) -> Result<NodeId>;
    fn create(&mut self, dir: NodeId, name: &str, kind: Kind) -> Result<NodeId>;
    /// Removes a file or an empty folder.
    fn remove(&mut self, dir: NodeId, name: &str) -> Result<()>;
    fn rename(&mut self, dir: NodeId, name: &str, new_dir: NodeId, new_name: &str) -> Result<()>;

    /// Where a symbolic link points (file systems without links have none).
    fn read_link(&mut self, id: NodeId) -> Result<String> {
        let _ = id;
        Err(Error::InvalidName)
    }

    /// Unix permission bits: kept by JustFS, quietly ignored by file systems
    /// that have none (as Linux does on a FAT stick).
    fn set_mode(&mut self, id: NodeId, mode: u16) -> Result<()> {
        let _ = (id, mode);
        Ok(())
    }

    fn symlink(&mut self, path: &str, target: &str) -> Result<NodeId> {
        let _ = (path, target);
        Err(Error::InvalidName)
    }

    /// A consistency check: the problems found.
    fn check(&mut self) -> Result<usize> {
        Ok(0)
    }

    /// The node at `path` from the root (`""` and `"/"` are the root),
    /// following links.
    fn lookup(&mut self, path: &str) -> Result<NodeId> {
        walk(self, path, true)
    }

    /// Like `lookup`, but a link at the end is returned itself.
    fn lookup_link(&mut self, path: &str) -> Result<NodeId> {
        walk(self, path, false)
    }

    fn read_all(&mut self, id: NodeId) -> Result<Vec<u8>> {
        let size = self.node(id)?.size as usize;
        let mut data = vec![0u8; size];
        let mut done = 0;
        while done < size {
            let n = self.read(id, done as u64, &mut data[done..])?;
            if n == 0 {
                break;
            }
            done += n;
        }
        data.truncate(done);
        Ok(data)
    }

    fn write_all(&mut self, id: NodeId, data: &[u8]) -> Result<()> {
        self.truncate(id, 0)?;
        if !data.is_empty() {
            self.write(id, 0, data)?;
        }
        Ok(())
    }

    /// Creates every missing folder of `path` (`mkdir -p`).
    fn create_dirs(&mut self, path: &str) -> Result<NodeId> {
        let mut id = ROOT;
        for part in path.split('/').filter(|p| !p.is_empty() && *p != ".") {
            if part == ".." {
                id = self.node(id)?.parent;
                continue;
            }
            id = match self.find(id, part) {
                Ok(child) => {
                    let child = if self.node(child)?.is_link() {
                        let path = join_up(self, id, part)?;
                        self.lookup(&path)?
                    } else {
                        child
                    };
                    if !self.node(child)?.is_dir() {
                        return Err(Error::NotDir);
                    }
                    child
                }
                Err(Error::NotFound) => self.create(id, part, Kind::Dir)?,
                Err(e) => return Err(e),
            };
        }
        Ok(id)
    }

    /// Creates or replaces the file at `path` with `data`.
    fn write_file(&mut self, path: &str, data: &[u8]) -> Result<NodeId> {
        let (dir, name) = split(path)?;
        let dir = self.lookup(dir)?;
        let id = match self.find(dir, name) {
            Ok(id) if self.node(id)?.is_link() => self.lookup(path)?,
            Ok(id) => id,
            Err(Error::NotFound) => self.create(dir, name, Kind::File)?,
            Err(e) => return Err(e),
        };
        if self.node(id)?.is_dir() {
            return Err(Error::IsDir);
        }
        self.write_all(id, data)?;
        Ok(id)
    }
}

/// The folder part and the last name of a path.
fn split(path: &str) -> Result<(&str, &str)> {
    let path = path.trim_end_matches('/');
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    crate::valid_name(name)?;
    Ok((dir, name))
}

/// The path of `name` in folder `dir`, from the root (for following a link
/// met while creating folders).
fn join_up<F: FileSystem + ?Sized>(fs: &mut F, dir: NodeId, name: &str) -> Result<String> {
    let mut parts = vec![String::from(name)];
    let mut id = dir;
    let mut guard = 0;
    while id != ROOT {
        let parent = fs.node(id)?.parent;
        let entry = fs.read_dir(parent)?.into_iter().find(|e| e.node == id).ok_or(Error::Corrupt)?;
        parts.push(entry.name);
        id = parent;
        guard += 1;
        if guard > 4096 {
            return Err(Error::Loop);
        }
    }
    parts.reverse();
    Ok(alloc::format!("/{}", parts.join("/")))
}

/// A path walk that follows links (for the file systems that have none,
/// a plain walk).
fn walk<F: FileSystem + ?Sized>(fs: &mut F, path: &str, follow_last: bool) -> Result<NodeId> {
    let mut budget = MAX_LINKS;
    walk_from(fs, ROOT, path, follow_last, &mut budget)
}

fn walk_from<F: FileSystem + ?Sized>(fs: &mut F, from: NodeId, path: &str, follow_last: bool, budget: &mut u32) -> Result<NodeId> {
    let mut id = if path.starts_with('/') { ROOT } else { from };
    let mut parts = path.split('/').filter(|p| !p.is_empty() && *p != ".").peekable();
    while let Some(part) = parts.next() {
        if part == ".." {
            id = fs.node(id)?.parent;
            continue;
        }
        let dir = id;
        id = fs.find(dir, part)?;
        if (parts.peek().is_some() || follow_last) && fs.node(id)?.kind == Kind::Link {
            if *budget == 0 {
                return Err(Error::Loop);
            }
            *budget -= 1;
            let target = fs.read_link(id)?;
            id = walk_from(fs, dir, &target, true, budget)?;
        } else if parts.peek().is_some() && fs.node(id)?.kind != Kind::Dir {
            return Err(Error::NotDir);
        }
    }
    Ok(id)
}

// ----------------------------------------------------------------------------
// Bytes on a block device

/// Reads `buf.len()` bytes at byte `offset` of the device.
pub fn read_bytes<D: BlockDevice + ?Sized>(dev: &mut D, offset: u64, buf: &mut [u8]) -> Result<()> {
    let mut block = [0u8; BLOCK_SIZE];
    let mut done = 0;
    while done < buf.len() {
        let at = offset + done as u64;
        let (b, within) = (at / BLOCK_SIZE as u64, (at % BLOCK_SIZE as u64) as usize);
        let n = (BLOCK_SIZE - within).min(buf.len() - done);
        dev.read_block(b, &mut block)?;
        buf[done..done + n].copy_from_slice(&block[within..within + n]);
        done += n;
    }
    Ok(())
}

/// Writes `data` at byte `offset` of the device (reading the blocks it
/// covers only in part first).
pub fn write_bytes<D: BlockDevice + ?Sized>(dev: &mut D, offset: u64, data: &[u8]) -> Result<()> {
    let mut block = [0u8; BLOCK_SIZE];
    let mut done = 0;
    while done < data.len() {
        let at = offset + done as u64;
        let (b, within) = (at / BLOCK_SIZE as u64, (at % BLOCK_SIZE as u64) as usize);
        let n = (BLOCK_SIZE - within).min(data.len() - done);
        if n < BLOCK_SIZE {
            dev.read_block(b, &mut block)?;
        }
        block[within..within + n].copy_from_slice(&data[done..done + n]);
        dev.write_block(b, &block)?;
        done += n;
    }
    Ok(())
}

// ----------------------------------------------------------------------------
// Calendar dates (FAT, exFAT and NTFS store times their own way; justOS
// counts seconds from 2000-01-01 00:00 UTC)

/// Days from 1970-01-01 to the date (proleptic Gregorian).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// The date of a day counted from 1970-01-01: (year, month, day).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

/// Seconds from 1970 to 2000.
pub const EPOCH_2000: i64 = 946_684_800;

/// justOS time (seconds since 2000) for a calendar date and time.
pub fn time_from_civil(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> u64 {
    let unix = days_from_civil(y, mo, d) * 86400 + (h * 3600 + mi * 60 + s) as i64;
    (unix - EPOCH_2000).max(0) as u64
}

/// The calendar date and time of a justOS time: (y, mo, d, h, mi, s).
pub fn civil_from_time(t: u64) -> (i64, u32, u32, u32, u32, u32) {
    let unix = t as i64 + EPOCH_2000;
    let (y, mo, d) = civil_from_days(unix.div_euclid(86400));
    let s = unix.rem_euclid(86400) as u32;
    (y, mo, d, s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 1, 1) * 86400, EPOCH_2000);
        assert_eq!(time_from_civil(2000, 1, 1, 0, 0, 0), 0);
        let t = time_from_civil(2026, 12, 7, 13, 45, 30);
        assert_eq!(civil_from_time(t), (2026, 12, 7, 13, 45, 30));
        assert_eq!(civil_from_time(time_from_civil(2024, 2, 29, 23, 59, 58)), (2024, 2, 29, 23, 59, 58));
    }
}

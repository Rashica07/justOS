//! ext4 and ext2 images made by Linux's tools (see make-images.sh): read
//! what they wrote.

use justext::{probe, ExtFs};
use justfs::{Error, FileSystem, Kind, MemDisk, ROOT};

fn image(name: &str) -> MemDisk {
    let path = format!("{}/tests/data/{name}.img.gz", env!("CARGO_MANIFEST_DIR"));
    let data = justzip::gunzip(&std::fs::read(path).unwrap()).unwrap();
    MemDisk { data, read_only: true }
}

const ALL: [(&str, &str, &str); 2] = [("ext4", "ext4", "Disco Linux"), ("ext2", "ext2", "Vecchio")];

fn big() -> Vec<u8> {
    let mut one = String::new();
    for i in 0..40 {
        one += &format!("riga {i:05} del file grande..........................................\n");
    }
    one.as_bytes().repeat(120)
}

#[test]
fn reads_what_linux_wrote() {
    for (name, kind, label) in ALL {
        let disk = image(name);
        assert!(probe(&disk.data[..4096]), "{name}");
        let mut fs = ExtFs::mount(disk).unwrap();
        assert_eq!((fs.kind(), fs.label().as_str()), (kind, label), "{name}");
        let mut root: Vec<String> = fs.read_dir(ROOT).unwrap().into_iter().map(|e| e.name).collect();
        root.sort();
        assert_eq!(root, ["Documenti", "LEGGIMI.TXT", "Vuota", "buco.bin", "corto", "grande.bin", "lost+found", "lungo", "molti"], "{name}");

        let id = fs.lookup("/LEGGIMI.TXT").unwrap();
        assert_eq!(fs.read_all(id).unwrap(), b"Ciao da Linux!\n", "{name}");
        // 2026-03-04 05:06:07 UTC, in seconds since 2000.
        assert_eq!(fs.node(id).unwrap().modified, 825_915_967, "{name}");

        let id = fs.lookup("grande.bin").unwrap();
        assert_eq!(fs.read_all(id).unwrap(), big(), "{name}");
        let mut part = [0u8; 100];
        assert_eq!(fs.read(id, 123_456, &mut part).unwrap(), 100);
        assert_eq!(part[..], big()[123_456..123_556], "{name}");

        let id = fs.lookup("buco.bin").unwrap();
        let data = fs.read_all(id).unwrap();
        assert_eq!(data.len(), 300_004, "{name}");
        assert_eq!(&data[..6], b"inizio");
        assert!(data[6..300_000].iter().all(|&b| b == 0), "{name}");
        assert_eq!(&data[300_000..], b"fine");

        let molti = fs.lookup("molti").unwrap();
        assert_eq!(fs.read_dir(molti).unwrap().len(), 300, "{name}");
        fs.lookup("molti/file-con-un-nome-piuttosto-lungo-299").unwrap();

        // Links, short (kept in the inode) and long (in a block).
        for path in ["corto", "lungo", "Documenti/Lettere importanti/perché così.txt"] {
            let id = fs.lookup(path).unwrap();
            assert!(!fs.read_all(id).unwrap().is_empty(), "{name} {path}");
        }
        let short = fs.lookup_link("corto").unwrap();
        assert_eq!(fs.node(short).unwrap().kind, Kind::Link);
        assert_eq!(fs.read_link(short).unwrap(), "LEGGIMI.TXT");

        let dir = fs.lookup("Documenti/Lettere importanti").unwrap();
        let parent = fs.node(dir).unwrap().parent;
        assert_eq!(fs.lookup("Documenti").unwrap(), parent, "{name}");
    }
}

#[test]
fn nothing_is_written() {
    for (name, ..) in ALL {
        let mut fs = ExtFs::mount(image(name)).unwrap();
        assert!(fs.read_only());
        assert_eq!(fs.create(ROOT, "x", Kind::File), Err(Error::ReadOnly));
        assert_eq!(fs.remove(ROOT, "LEGGIMI.TXT"), Err(Error::ReadOnly));
    }
}

/// A damaged disk gives errors, never a crash.
#[test]
fn damage_does_not_crash() {
    for (name, ..) in ALL {
        let good = image(name).data;
        // Where the superblock, the group descriptors and the inodes are.
        let mut seed = 0x1234_5678u32;
        for _ in 0..600 {
            let mut data = good.clone();
            for _ in 0..24 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let at = 1024 + seed as usize % (200 * 1024);
                data[at] ^= (seed >> 11) as u8 | 1;
            }
            let Ok(mut fs) = ExtFs::mount(MemDisk { data, read_only: true }) else { continue };
            walk(&mut fs, ROOT, 0);
        }
    }
}

fn walk(fs: &mut ExtFs<MemDisk>, dir: u32, depth: u32) {
    let Ok(entries) = fs.read_dir(dir) else { return };
    for e in entries.into_iter().take(40) {
        let _ = fs.read_link(e.node);
        let mut buf = [0u8; 5000];
        let _ = fs.read(e.node, 0, &mut buf);
        let _ = fs.read(e.node, 250_000, &mut buf);
        if e.kind == Kind::Dir && depth < 3 {
            walk(fs, e.node, depth + 1);
        }
    }
}

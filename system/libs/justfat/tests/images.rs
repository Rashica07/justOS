//! FAT12, FAT16, FAT32 and exFAT images made by Linux's tools (see
//! make-images.sh): read what Linux wrote, write, and read it back. When
//! the checkers of dosfstools and exfatprogs are installed, they check
//! what justOS wrote, too.

use justfat::{FatFs, Flavor};
use justfs::{BlockDevice, Error, FileSystem, Kind, MemDisk, NoClock, ROOT};

fn image(name: &str) -> MemDisk {
    let path = format!("{}/tests/data/{name}.img.gz", env!("CARGO_MANIFEST_DIR"));
    let gz = std::fs::read(path).unwrap();
    let mut data = justzip::gunzip(&gz).unwrap();
    let rest = data.len() % justfs::BLOCK_SIZE;
    if rest != 0 {
        data.resize(data.len() + justfs::BLOCK_SIZE - rest, 0);
    }
    MemDisk { data, read_only: false }
}

fn mount(name: &str) -> FatFs<MemDisk> {
    FatFs::mount(image(name), &NoClock).unwrap()
}

const ALL: [(&str, Flavor, &str); 4] = [
    ("fat12", Flavor::Fat12, "CHIAVETTA"),
    ("fat16", Flavor::Fat16, "SD CARD"),
    ("fat32", Flavor::Fat32, "USB32"),
    ("exfat", Flavor::ExFat, "Disco exFAT"),
];

fn expected_big() -> Vec<u8> {
    let mut one = String::new();
    for i in 0..40 {
        one += &format!("riga {i:05} del file grande..........................................\n");
    }
    one.as_bytes().repeat(60)
}

#[test]
fn reads_what_linux_wrote() {
    for (name, flavor, label) in ALL {
        let mut fs = mount(name);
        assert_eq!(fs.flavor(), flavor, "{name}");
        assert_eq!(fs.label(), label, "{name}");
        let mut root: Vec<String> = fs.read_dir(ROOT).unwrap().into_iter().map(|e| e.name).collect();
        root.sort();
        assert_eq!(root, ["Documenti", "LEGGIMI.TXT", "Vuota", "grande.bin", "lower.txt", "nascosto.txt"], "{name}");
        let id = fs.lookup("/LEGGIMI.TXT").unwrap();
        assert_eq!(fs.read_all(id).unwrap(), b"Ciao da Windows!\r\n");
        let id = fs.lookup("/leggimi.txt").unwrap();
        assert_eq!(fs.read_all(id).unwrap(), b"Ciao da Windows!\r\n", "{name}: names without regard to case");
        let id = fs.lookup("Documenti/Lettere importanti/Lettera alla nonna del 2026.txt").unwrap();
        assert_eq!(fs.read_all(id).unwrap(), b"Cara nonna,\n");
        let id = fs.lookup("/DOCUMENTI/PERCHÉ COSÌ.TXT").unwrap();
        assert_eq!(fs.read_all(id).unwrap(), b"accenti\n");
        let id = fs.lookup("/grande.bin").unwrap();
        let big = expected_big();
        assert_eq!(fs.node(id).unwrap().size, big.len() as u64);
        assert_eq!(fs.read_all(id).unwrap(), big, "{name}: the big file");
        // A read from the middle, across clusters.
        let mut part = vec![0u8; 5000];
        assert_eq!(fs.read(id, 12345, &mut part).unwrap(), 5000);
        assert_eq!(part, big[12345..17345]);
        let docs = fs.lookup("/Documenti").unwrap();
        assert_eq!(fs.read_dir(docs).unwrap().len(), 42);
        let empty = fs.lookup("/Vuota").unwrap();
        assert!(fs.read_dir(empty).unwrap().is_empty());
        let docs = fs.lookup("/Documenti").unwrap();
        assert_eq!(fs.node(docs).unwrap().kind, Kind::Dir);
        assert_eq!(fs.node(docs).unwrap().parent, ROOT);
        assert_eq!(fs.lookup("/nope"), Err(Error::NotFound));
        assert_eq!(fs.check().unwrap(), 0, "{name}");
        let (total, free) = fs.space();
        assert!(free > 0 && free < total, "{name}");
    }
    // mtools marked it hidden on FAT.
    let mut fs = mount("fat32");
    let id = fs.lookup("/nascosto.txt").unwrap();
    assert_ne!(fs.node(id).unwrap().flags & justfs::FLAG_HIDDEN, 0);
}

#[test]
fn writes() {
    for (name, ..) in ALL {
        let mut fs = mount(name);
        let free0 = fs.space().1;
        // A new folder with files of every kind of name.
        let dir = fs.create_dirs("/Nuova cartella/Foto 2026").unwrap();
        for n in ["SHORT.TXT", "short2.txt", "Un nome lungo con spazi.jpeg", "perché.txt", ".nascosto", "a.b.c.d"] {
            let id = fs.create(dir, n, Kind::File).unwrap();
            fs.write(id, 0, n.as_bytes()).unwrap();
        }
        assert_eq!(fs.create(dir, "short.txt", Kind::File), Err(Error::Exists));
        assert_eq!(fs.create(dir, "a:b", Kind::File), Err(Error::InvalidName));
        let mut names: Vec<String> = fs.read_dir(dir).unwrap().into_iter().map(|e| e.name).collect();
        names.sort();
        assert_eq!(names, [".nascosto", "SHORT.TXT", "Un nome lungo con spazi.jpeg", "a.b.c.d", "perché.txt", "short2.txt"], "{name}");
        // A file of many clusters, written in pieces, with a hole.
        let id = fs.write_file("/Nuova cartella/dati.bin", b"").unwrap();
        let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        for (k, piece) in data.chunks(7000).enumerate() {
            fs.write(id, (k * 7000) as u64, piece).unwrap();
        }
        fs.write(id, 400_000, b"fine").unwrap();
        let back = fs.read_all(id).unwrap();
        assert_eq!(back.len(), 400_004);
        assert_eq!(&back[..300_000], &data[..]);
        assert!(back[300_000..400_000].iter().all(|&b| b == 0), "{name}: the hole reads as zeros");
        fs.truncate(id, 1000).unwrap();
        assert_eq!(fs.read_all(id).unwrap(), &data[..1000]);
        // Rename within a folder and across folders, also a folder.
        fs.rename(dir, "SHORT.TXT", dir, "Corto rinominato.txt").unwrap();
        let root_dir = fs.lookup("/Nuova cartella").unwrap();
        fs.rename(dir, "perché.txt", ROOT, "spostato.txt").unwrap();
        fs.rename(root_dir, "Foto 2026", ROOT, "Foto").unwrap();
        let id = fs.lookup("/Foto/Corto rinominato.txt").unwrap();
        assert_eq!(fs.read_all(id).unwrap(), b"SHORT.TXT");
        let id = fs.lookup("/spostato.txt").unwrap();
        assert_eq!(fs.read_all(id).unwrap(), "perché.txt".as_bytes());
        // Only case changes.
        fs.rename(ROOT, "spostato.txt", ROOT, "Spostato.TXT").unwrap();
        assert!(fs.read_dir(ROOT).unwrap().iter().any(|e| e.name == "Spostato.TXT"), "{name}");
        let foto = fs.lookup("/Foto").unwrap();
        assert_eq!(fs.rename(ROOT, "Foto", foto, "x"), Err(Error::InvalidName));
        // Remove.
        assert_eq!(fs.remove(ROOT, "Foto"), Err(Error::NotEmpty));
        let foto = fs.lookup("/Foto").unwrap();
        for e in fs.read_dir(foto).unwrap() {
            fs.remove(foto, &e.name).unwrap();
        }
        fs.remove(ROOT, "Foto").unwrap();
        fs.remove(ROOT, "grande.bin").unwrap();
        assert_eq!(fs.lookup("/grande.bin"), Err(Error::NotFound));
        // Many files: the folder grows (the fixed root of FAT12/16 fills up).
        let many = fs.lookup("/Nuova cartella").unwrap();
        for i in 0..200 {
            fs.write_file(&format!("/Nuova cartella/file numero {i} con un nome lungo.txt"), format!("{i}").as_bytes()).unwrap();
        }
        assert_eq!(fs.read_dir(many).unwrap().len(), 201);
        assert_eq!(fs.check().unwrap(), 0, "{name}");
        fs.sync().unwrap();
        // Mounted again from what is on the disk.
        let disk = fs.device().data.clone();
        let mut again = FatFs::mount(MemDisk { data: disk.clone(), read_only: true }, &NoClock).unwrap();
        let id = again.lookup("/Nuova cartella/file numero 199 con un nome lungo.txt").unwrap();
        assert_eq!(again.read_all(id).unwrap(), b"199");
        let id = again.lookup("/Nuova cartella/dati.bin").unwrap();
        assert_eq!(again.read_all(id).unwrap(), &data[..1000]);
        assert_eq!(again.check().unwrap(), 0);
        assert_eq!(again.space().1, fs.space().1);
        assert!(free0 > 0);
        assert_eq!(again.create(ROOT, "x", Kind::File), Err(Error::ReadOnly));
        fsck(name, &disk);
    }
}

#[test]
fn full_volume() {
    let mut fs = mount("fat12");
    let id = fs.create(ROOT, "pieno.bin", Kind::File).unwrap();
    let chunk = vec![0xAB; 64 * 1024];
    let mut at = 0u64;
    loop {
        match fs.write(id, at, &chunk) {
            Ok(_) => at += chunk.len() as u64,
            Err(e) => {
                assert_eq!(e, Error::NoSpace);
                break;
            }
        }
    }
    assert!(at > 0);
    assert_eq!(fs.check().unwrap(), 0);
    fs.remove(ROOT, "pieno.bin").unwrap();
    assert_eq!(fs.check().unwrap(), 0);
}

/// The checker of dosfstools or exfatprogs, when installed, must find
/// nothing wrong.
fn fsck(name: &str, disk: &[u8]) {
    let tool = if name == "exfat" { "fsck.exfat" } else { "fsck.fat" };
    let path = std::env::temp_dir().join(format!("justfat-{name}-{}.img", std::process::id()));
    std::fs::write(&path, disk).unwrap();
    let out = std::process::Command::new(tool).arg("-n").arg(&path).output();
    if std::env::var("JUSTFAT_KEEP").is_err() {
        let _ = std::fs::remove_file(&path);
    }
    let Ok(out) = out else { return }; // not installed
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{tool} on {name}:\n{text}");
}

#[allow(dead_code)]
fn _is_block_device<D: BlockDevice>(_: &D) {}

/// What other tools get slightly wrong and Linux opens all the same.
#[test]
fn opens_what_is_a_little_off() {
    type Change = fn(&mut MemDisk);
    let cases: [(&str, bool, Change); 5] = [
        ("no jump", false, |d| d.data[0] = 0),
        ("root entries written", false, |d| d.data[17..19].copy_from_slice(&512u16.to_le_bytes())),
        ("FATs a sector short", false, |d| {
            // The volume says it has as many clusters more as a sector counts.
            let total = u32::from_le_bytes(d.data[32..36].try_into().unwrap());
            let fat = u32::from_le_bytes(d.data[36..40].try_into().unwrap());
            let first = u16::from_le_bytes([d.data[14], d.data[15]]) as u32 + d.data[16] as u32 * fat;
            let most = first + (fat * 128 + 100) * d.data[13] as u32;
            assert!(most > total);
            d.data[32..36].copy_from_slice(&most.to_le_bytes());
            d.data.resize(most.next_multiple_of(8) as usize * 512, 0);
        }),
        ("larger than its partition", true, |d| {
            let total = u32::from_le_bytes(d.data[32..36].try_into().unwrap());
            d.data[32..36].copy_from_slice(&(total + 64).to_le_bytes());
        }),
        ("both", true, |d| {
            d.data[0] = 0;
            let total = u32::from_le_bytes(d.data[32..36].try_into().unwrap());
            d.data[32..36].copy_from_slice(&(total + 64).to_le_bytes());
        }),
    ];
    for (what, read_only, change) in cases {
        let mut disk = image("fat32");
        change(&mut disk);
        let mut fs = FatFs::mount(disk, &NoClock).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(fs.flavor(), Flavor::Fat32, "{what}");
        assert_eq!(fs.read_only(), read_only, "{what}");
        let id = fs.lookup("/grande.bin").unwrap();
        assert_eq!(fs.read_all(id).unwrap(), expected_big(), "{what}");
    }
}

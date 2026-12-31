//! Compresses the catalogs: forty of them as they are written would take
//! megabytes of the kernel, and so of each system update.

use std::{env, fs, path::Path};

fn main() {
    let out = env::var("OUT_DIR").expect("OUT_DIR");
    println!("cargo:rerun-if-changed=src");
    for entry in fs::read_dir("src").expect("src") {
        let path = entry.expect("src").path();
        if path.extension().is_some_and(|e| e == "txt") {
            let name = path.file_stem().expect("a name").to_string_lossy();
            let text = fs::read(&path).expect("a catalog");
            fs::write(Path::new(&out).join(format!("{name}.z")), justzip::deflate_raw(&text)).expect("OUT_DIR");
        }
    }
}

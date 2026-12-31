//! Compiles QuickJS and the shim with clang, then links them with the parts of
//! musl's C library they use into one object whose only visible symbols are
//! the interface of `c/shim.c`. So nothing else of the program can end up
//! calling its math functions (which pass floats in SSE registers, unlike the
//! soft-float code around them), and it takes nothing from the program but the
//! `jh_*` functions.
//!
//! Needs clang and musl's development files (Debian/Ubuntu: clang musl-dev);
//! `MUSL_INCLUDE` and `MUSL_LIB` say where else to find them.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn run(command: &mut Command) -> String {
    let out = command.output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(out.status.success(), "{command:?}:\n{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let include = env::var("MUSL_INCLUDE").unwrap_or_else(|_| "/usr/include/x86_64-linux-musl".into());
    let lib = env::var("MUSL_LIB").unwrap_or_else(|_| "/usr/lib/x86_64-linux-musl".into());
    println!("cargo:rerun-if-changed=c");
    println!("cargo:rerun-if-changed=quickjs");
    println!("cargo:rerun-if-env-changed=MUSL_INCLUDE");
    println!("cargo:rerun-if-env-changed=MUSL_LIB");
    let resource = run(Command::new("clang").arg("-print-resource-dir"));

    let mut objects = Vec::new();
    for source in ["quickjs/quickjs.c", "quickjs/libregexp.c", "quickjs/libunicode.c", "quickjs/dtoa.c", "quickjs/cutils.c", "c/shim.c"] {
        let object = out.join(PathBuf::from(source).file_stem().expect("a file")).with_extension("o");
        run(Command::new("clang")
            .args(["--target=x86_64-linux-musl", "-c", "-O2", "-fPIE", "-fno-stack-protector", "-fno-unwind-tables", "-fno-asynchronous-unwind-tables", "-w"])
            .args(["-D_GNU_SOURCE", "-DNDEBUG", "-D__STDC_NO_ATOMICS__=1"])
            .args(["-nostdinc", "-isystem", &include, "-isystem", &format!("{resource}/include"), "-Iquickjs"])
            .arg(source)
            .arg("-o")
            .arg(&object));
        objects.push(object);
    }

    let whole = out.join("justjs_all.o");
    run(Command::new("ld").args(["-r", "-o"]).arg(&whole).args(&objects).arg(format!("{lib}/libc.a")));
    let mut keep = Command::new("objcopy");
    for symbol in ["justjs_new", "justjs_eval", "justjs_result", "justjs_free", "justjs_put", "justjs_take"] {
        keep.arg(format!("--keep-global-symbol={symbol}"));
    }
    run(keep.arg(&whole));

    let archive = out.join("libjustjsc.a");
    let _ = std::fs::remove_file(&archive);
    run(Command::new("ar").arg("crs").arg(&archive).arg(&whole));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=justjsc");
}

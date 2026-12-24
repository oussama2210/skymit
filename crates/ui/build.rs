//! `eframe` needs these parts of Windows, but our toolchain has no import
//! libraries for them. Its linker can also read the names straight from
//! a DLL. It gets a folder with only these files, so that nothing else is taken
//! from Windows.

use std::path::Path;
use std::{env, fs};

const NEEDED: [&str; 4] = ["advapi32.dll", "gdi32.dll", "opengl32.dll", "shell32.dll"];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_ABI").as_deref() != Ok("llvm") {
        return;
    }
    let windows = env::var_os("SystemRoot").expect("Windows says where it is");
    let system = Path::new(&windows).join("System32");
    let out = env::var_os("OUT_DIR").expect("cargo sets it");
    let out = Path::new(&out);
    for name in NEEDED {
        fs::copy(system.join(name), out.join(name)).expect("it is a part of Windows");
    }
    println!("cargo:rustc-link-search=native={}", out.display());
}

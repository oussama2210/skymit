//! Gives `skymitt.exe` its icon, its name, and a manifest. Written by hand,
//! because our toolchain has no resource compiler. The linker reads the
//! file as it is. The format: https://learn.microsoft.com/windows/win32/menurc/resourceheader

use std::path::Path;
use std::{env, fs};

const ICON: &str = "../../docs/brand/skymitt.ico";

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

/// No administrator rights. And no terminal window when somebody clicks on the
/// icon: Windows 11 24H2 and newer open one only for programs that ask for it.
/// In a terminal, the program still writes into that one.
/// https://learn.microsoft.com/windows/console/console-allocation-policy
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <consoleAllocationPolicy xmlns="http://schemas.microsoft.com/SMI/2024/WindowsSettings">detached</consoleAllocationPolicy>
    </windowsSettings>
  </application>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    let icon = fs::read(ICON).expect("the icon");
    // An empty one says that this is the 32-bit format.
    let mut all = resource(0, 0, &[]);
    let (group, pictures) = icons(&icon);
    for (id, picture) in (1..).zip(pictures) {
        all.extend(resource(RT_ICON, id, picture));
    }
    all.extend(resource(RT_GROUP_ICON, 1, &group));
    all.extend(resource(RT_VERSION, 1, &version()));
    all.extend(resource(RT_MANIFEST, 1, MANIFEST.as_bytes()));
    let out = env::var_os("OUT_DIR").expect("cargo sets it");
    let file = Path::new(&out).join("skymitt.res");
    fs::write(&file, all).expect("a file in the build folder");
    println!("cargo:rustc-link-arg-bins={}", file.display());
}

fn resource(kind: u16, id: u16, data: &[u8]) -> Vec<u8> {
    let mut all = Vec::new();
    for number in [u32::try_from(data.len()).expect("a small file"), 32] {
        all.extend(number.to_le_bytes());
    }
    // 0xFFFF means that a number follows, not a name.
    for number in [0xFFFF, kind, 0xFFFF, id] {
        all.extend(number.to_le_bytes());
    }
    all.extend([0; 4]);
    // Can be moved, only for reading, for every language.
    for number in [if kind == 0 { 0 } else { 0x1030_u16 }, 0] {
        all.extend(number.to_le_bytes());
    }
    all.extend([0; 8]);
    all.extend(data);
    fill_up(&mut all);
    all
}

fn fill_up(all: &mut Vec<u8>) {
    all.resize(all.len().next_multiple_of(4), 0);
}

/// The list in an icon file says where each picture is. In a program, it has the
/// number of the picture instead.
fn icons(file: &[u8]) -> (Vec<u8>, Vec<&[u8]>) {
    let number =
        |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().expect("4 bytes")) as usize;
    let count = u16::from_le_bytes([file[4], file[5]]);
    let mut group = file[..6].to_vec();
    let mut pictures = Vec::new();
    for id in 1..=count {
        let entry = 6 + 16 * usize::from(id - 1);
        group.extend(&file[entry..entry + 12]);
        group.extend(id.to_le_bytes());
        let (length, begin) = (number(entry + 8), number(entry + 12));
        pictures.push(&file[begin..begin + length]);
    }
    (group, pictures)
}

/// What Windows shows about the program, such as in the Task Manager.
fn version() -> Vec<u8> {
    let number = |name: &str| -> u32 {
        let value = env::var(format!("CARGO_PKG_VERSION_{name}")).expect("cargo sets it");
        value.parse().expect("a number")
    };
    let high = number("MAJOR") << 16 | number("MINOR");
    let low = number("PATCH") << 16;
    // Signature, version of the format, file, product, no flags, Windows, a program.
    let fixed = [
        0xFEEF_04BD,
        0x1_0000,
        high,
        low,
        high,
        low,
        0x3F,
        0,
        0x4_0004,
        1,
        0,
        0,
        0,
    ];
    let fixed: Vec<u8> = fixed.iter().flat_map(|n: &u32| n.to_le_bytes()).collect();
    let version = env::var("CARGO_PKG_VERSION").expect("cargo sets it");
    let words = [
        ("FileDescription", "Skymitt"),
        ("ProductName", "Skymitt"),
        ("OriginalFilename", "skymitt.exe"),
        ("InternalName", "skymitt"),
        ("FileVersion", &version),
        ("ProductVersion", &version),
    ];
    let words: Vec<_> = words
        .iter()
        .map(|(name, words)| block(name, &wide(words), true, &[]))
        .collect();
    // American English, Unicode.
    let table = block("040904B0", &[], true, &words);
    let texts = block("StringFileInfo", &[], true, &[table]);
    let language = block("Translation", &[0x09, 0x04, 0xB0, 0x04], false, &[]);
    let languages = block("VarFileInfo", &[], true, &[language]);
    block("VS_VERSION_INFO", &fixed, false, &[texts, languages])
}

fn wide(words: &str) -> Vec<u8> {
    let letters = words.encode_utf16().chain([0]);
    letters.flat_map(u16::to_le_bytes).collect()
}

fn block(name: &str, value: &[u8], is_text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let short = |length: usize| u16::try_from(length).expect("a short text").to_le_bytes();
    let mut all = vec![0; 2];
    // Texts are counted in letters.
    all.extend(short(if is_text {
        value.len() / 2
    } else {
        value.len()
    }));
    all.extend(u16::from(is_text).to_le_bytes());
    all.extend(wide(name));
    fill_up(&mut all);
    all.extend(value);
    for child in children {
        fill_up(&mut all);
        all.extend(child);
    }
    let length = short(all.len());
    all[..2].copy_from_slice(&length);
    all
}

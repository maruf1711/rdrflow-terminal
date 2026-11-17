//! Puts the rdrflow icon into the Windows executable, so Explorer, the taskbar and shortcuts
//! show the brand mark. The toolchain here ships `windres` without a C preprocessor, so the
//! compiled resource file (.res) is written directly and `windres` only converts it to an
//! object file. If that fails the build still succeeds, just without the icon.

use std::path::PathBuf;
use std::process::Command;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

/// One entry of a .res file: 32-byte header with numeric type and name, then the data,
/// padded to a 4-byte boundary.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    for v in [0xFFFF, kind, 0xFFFF, id] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // data version
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0x0409u16.to_le_bytes()); // language: English (US)
    out.extend_from_slice(&0u32.to_le_bytes()); // version
    out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

/// Turns an .ico file into a .res: one RT_ICON per image and the RT_GROUP_ICON that lists them.
fn res_from_ico(ico: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |o: usize| ico.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| ico.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if u16_at(0)? != 0 || u16_at(2)? != 1 {
        return None;
    }
    let count = u16_at(4)? as usize;
    // the empty resource every .res file starts with
    let mut out = Vec::new();
    resource(&mut out, 0, 0, 0, &[]);
    let mut group = Vec::new();
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&(count as u16).to_le_bytes());
    for k in 0..count {
        let e = 6 + 16 * k;
        let (size, offset) = (u32_at(e + 8)? as usize, u32_at(e + 12)? as usize);
        let id = (k + 1) as u16;
        resource(&mut out, RT_ICON, id, 0x1010, ico.get(offset..offset + size)?);
        // group entry: the first 12 bytes of the file entry, then the icon's resource id
        group.extend_from_slice(ico.get(e..e + 12)?);
        group.extend_from_slice(&id.to_le_bytes());
    }
    resource(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    Some(out)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/rdrflow.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets").join("rdrflow.ico");
    let Some(res) = std::fs::read(&ico).ok().and_then(|b| res_from_ico(&b)) else {
        println!("cargo:warning=assets/rdrflow.ico is missing or unreadable (run assets/make_icon.py): building without an icon");
        return;
    };
    let res_path = out.join("rdrflow.res");
    let obj = out.join("rdrflow_res.o");
    if std::fs::write(&res_path, res).is_err() {
        return;
    }
    match Command::new("windres").arg("-J").arg("res").arg("-i").arg(&res_path).arg("-O").arg("coff").arg("-o").arg(&obj).output() {
        Ok(o) if o.status.success() => {
            // only the terminal gets the icon, not the command-line probe
            println!("cargo:rustc-link-arg-bin=rdrflow-terminal={}", obj.display());
        }
        Ok(o) => println!("cargo:warning=windres failed ({}): building without an icon", String::from_utf8_lossy(&o.stderr).trim()),
        Err(e) => println!("cargo:warning=windres not found ({}): building without an icon", e),
    }
}

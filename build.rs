// Embeds the microphone filter (native\bin\SoundpadImprovedApo.dll, built by native\build.cmd)
// when it exists. Without it the app still builds; installing the filter then reports it.
// Also gives the exe what a Windows program has: name, version, publisher, icon, manifest.
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo::rustc-check-cfg=cfg(apo_dll)");
    println!("cargo::rerun-if-changed=native/bin");
    let dll = Path::new("native/bin/SoundpadImprovedApo.dll");
    if let Ok(path) = dll.canonicalize() {
        println!("cargo::rerun-if-changed=native/bin/SoundpadImprovedApo.dll");
        println!("cargo::rustc-cfg=apo_dll");
        println!("cargo::rustc-env=SPI_APO_DLL={}", path.display());
    }
    // The exe runs from wherever it was downloaded: the DLLs it needs are taken from System32
    // only, never from a file of the same name left beside it.
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo::rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    if env::var("CARGO_CFG_WINDOWS").is_ok() {
        windows_resources();
    }
}

/// Properties > Details, Task Manager and the taskbar read these from the exe; without them an
/// exe is an anonymous file, which is also how Windows' antivirus first sees it. The version is
/// the one the CI gives (SPI_VERSION), else Cargo.toml's.
fn windows_resources() {
    println!("cargo::rerun-if-env-changed=SPI_VERSION");
    println!("cargo::rerun-if-changed=docs/logo.png");
    println!("cargo::rerun-if-changed=res/bruitage.manifest");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let version = env::var("SPI_VERSION")
        .or_else(|_| env::var("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION");
    let part = |i: usize| -> u32 {
        version
            .split('.')
            .nth(i)
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    };

    // The logo is a 256 x 256 PNG, which an .ico can hold as it is (Windows Vista and later).
    let png = fs::read("docs/logo.png").expect("docs/logo.png");
    assert!(
        png.get(16..24) == Some(&[0, 0, 1, 0, 0, 0, 1, 0]),
        "docs/logo.png must be 256 x 256"
    );
    let mut ico = vec![0, 0, 1, 0, 1, 0]; // one icon
    ico.extend([0, 0, 0, 0, 1, 0, 32, 0]); // 256 x 256 (stored as 0), 1 plane, 32 bits
    ico.extend((png.len() as u32).to_le_bytes());
    ico.extend(22u32.to_le_bytes()); // where the image starts
    ico.extend(&png);
    let ico_path = out.join("bruitage.ico");
    fs::write(&ico_path, ico).expect("write the icon");

    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    // The resource compilers read a path with forward slashes the same way.
    let slashed = |p: &Path| p.display().to_string().replace('\\', "/");
    let rc = format!(
        r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040C04B0"
    BEGIN
      VALUE "CompanyName", "Augaton"
      VALUE "FileDescription", "Bruitage - soundboard pour Windows"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "bruitage"
      VALUE "LegalCopyright", "Copyright 2026 Augaton. Licence MIT."
      VALUE "OriginalFilename", "bruitage.exe"
      VALUE "ProductName", "Bruitage"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x040C, 1200
  END
END
"#,
        icon = slashed(&ico_path),
        manifest = slashed(&root.join("res/bruitage.manifest")),
        a = part(0),
        b = part(1),
        c = part(2),
    );
    let rc_path = out.join("bruitage.rc");
    fs::write(&rc_path, rc).expect("write the resource script");
    // Optional: a machine without a resource compiler still builds the app, without them. The
    // CI checks that its exe has them.
    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_optional()
        .expect("resources");
}

//! Windows: embed the app icon (resource ID 1, which GPUI loads for its windows) and version
//! info, so Explorer, the taskbar and the title bar show TuneLens. Regenerate the icon with
//! `python -I resources/make_icon.py`.

fn main() {
    println!("cargo:rerun-if-changed=resources/tunelens.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR")
        .unwrap()
        .replace('\\', "/");
    let version = env!("CARGO_PKG_VERSION");
    let mut parts: Vec<&str> = version.split(['.', '-']).take(3).collect();
    parts.resize(3, "0");
    let numeric = format!("{},{},{},0", parts[0], parts[1], parts[2]);
    let rc = format!(
        r#"#include <winver.h>
1 ICON "{dir}/resources/tunelens.ico"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "TuneLens"
      VALUE "ProductName", "TuneLens"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "tunelens-gui.exe"
      VALUE "InternalName", "tunelens-gui"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("tunelens.rc");
    std::fs::write(&path, rc).unwrap();
    embed_resource::compile(&path, embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}

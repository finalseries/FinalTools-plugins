//! What Windows shows of a plug-in's program: the volume plug-in, Windows' own mixer and the task manager take the name and
//! the picture from the file. Without them it is `roon` with the picture of any program, not 音乐 with its own.
//!
//! `ft-store pack` refuses a program without its name.

use std::path::Path;

/// For `main` of a plug-in's `build.rs`: the name and the icon beside it, `plugin.json` and `icon.png`, become its program's.
pub fn embed() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=plugin.json");
    println!("cargo:rerun-if-changed=icon.png");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let of_cargo = |name: &str| std::env::var(name).expect("Cargo sets it for a build script");
    let out = of_cargo("OUT_DIR");
    let out = Path::new(&out);
    let manifest = std::fs::read("plugin.json").expect("the plug-in's plugin.json");
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).expect("it is JSON");
    let name = manifest["name"].as_str().expect("the plug-in's name");
    let version = ["MAJOR", "MINOR", "PATCH"].map(|p| of_cargo(&format!("CARGO_PKG_VERSION_{p}")));
    let png = std::fs::read("icon.png").expect("the plug-in's icon.png");
    let write = |file: &str, what: &[u8]| {
        std::fs::write(out.join(file), what).expect("the folder is Cargo's");
    };
    write("about.ico", &icon(&png));
    write("about.rc", about(name, &version).as_bytes());
    embed_resource::compile(
        out.join("about.rc"),
        embed_resource::ParamsIncludeDirs([out]),
    )
    .manifest_required()
    .expect("the resource compiler of the Windows SDK");
}

/// What the resource compiler reads.
fn about(name: &str, [major, minor, patch]: &[String; 3]) -> String {
    let name = quoted(name);
    format!(
        r#"1 ICON "about.ico"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404b0"
    BEGIN
      VALUE "FileDescription", {name}
      VALUE "FileVersion", "{major}.{minor}.{patch}"
      VALUE "ProductName", "FinalTools"
      VALUE "ProductVersion", "{major}.{minor}.{patch}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x804, 0x4b0
  END
END
"#
    )
}

/// A text for the resource compiler, by its numbers: it reads the file in the computer's own code page.
fn quoted(text: &str) -> String {
    let units: String = text.encode_utf16().map(|u| format!("\\x{u:04x}")).collect();
    format!("L\"{units}\"")
}

/// An icon file of one picture, which is a PNG of 256 by 256.
fn icon(png: &[u8]) -> Vec<u8> {
    assert_eq!(
        png.get(16..24),
        Some(&[0, 0, 1, 0, 0, 0, 1, 0][..]),
        "icon.png is 256 by 256"
    );
    // One icon. 0 stands for 256; one plane, 32 bits; the picture begins after these 22 bytes.
    let mut icon = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    icon.extend((png.len() as u32).to_le_bytes());
    icon.extend(22u32.to_le_bytes());
    icon.extend(png);
    icon
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_the_same_in_every_code_page() {
        assert_eq!(quoted("音乐 A\""), r#"L"\x97f3\x4e50\x0020\x0041\x0022""#);
        let about = about("音乐", &["1", "2", "3"].map(String::from));
        assert!(about.is_ascii());
        assert!(about.contains("FILEVERSION 1,2,3,0"));
    }

    #[test]
    fn an_icon_is_the_picture_after_what_tells_of_it() {
        let png = include_bytes!("../../../plugins/volume/icon.png");
        let icon = icon(png);
        assert_eq!(icon[..6], [0, 0, 1, 0, 1, 0]);
        assert_eq!(icon[14..18], (png.len() as u32).to_le_bytes());
        assert_eq!(&icon[22..], png);
    }

    #[test]
    #[should_panic(expected = "256 by 256")]
    fn a_small_picture_is_told() {
        icon(&[0; 24]);
    }
}

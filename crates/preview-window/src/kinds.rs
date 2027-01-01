//! Which files a preview does not open: those that would run.

use std::ffi::OsStr;

/// Extensions of files that are programs, or that have a program run by what is in them or by where they lead.
const PROGRAMS: &[&str] = &[
    "exe",
    "com",
    "scr",
    "pif",
    "cpl",
    "msi",
    "msp",
    "msix",
    "appx",
    "appinstaller",
    "application",
    "jar",
    "xll",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "psd1",
    "vb",
    "vbs",
    "vbe",
    "js",
    "jse",
    "ws",
    "wsf",
    "wsh",
    "wsc",
    "sct",
    "hta",
    "py",
    "pyw",
    "pyc",
    "pyz",
    "reg",
    "inf",
    "msc",
    "chm",
    "scf",
    "lnk",
    "url",
    "appref-ms",
    "settingcontent-ms",
    "library-ms",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Program,
    /// Windows would take the name for another file's.
    Odd,
}

/// By the name alone, whatever is in the file. `risky` is what Windows holds for one, by the extension with its dot.
pub fn of(name: &OsStr, risky: impl Fn(&str) -> bool) -> Kind {
    let name = name.to_string_lossy();
    let end = name.trim_end_matches(['.', ' ']);
    let extension = end.rsplit_once('.').map(|(_, e)| e.trim().to_lowercase());
    if let Some(extension) = extension.filter(|e| !e.is_empty()) {
        if PROGRAMS.contains(&extension.as_str()) || risky(&format!(".{extension}")) {
            return Kind::Program;
        }
    }
    if end.len() < name.len() || end.is_empty() {
        return Kind::Odd;
    }
    Kind::Plain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(name: &str) -> Kind {
        of(OsStr::new(name), |e| e == ".gadget")
    }

    #[test]
    fn what_would_run_is_told_by_its_last_extension() {
        for extension in PROGRAMS {
            assert_eq!(kind(&format!("a.{extension}")), Kind::Program);
            let loud = format!("photo.jpg.{}", extension.to_uppercase());
            assert_eq!(kind(&loud), Kind::Program);
        }
        assert_eq!(kind("a.gadget"), Kind::Program, "Windows says so");
        assert_eq!(kind(".bat"), Kind::Program);
        for plain in [
            "a.jpg",
            "exe",
            "a.exe.txt",
            "Makefile",
            "a b.docx",
            ".profile",
        ] {
            assert_eq!(kind(plain), Kind::Plain, "{plain}");
        }
        // Opened by name these would be `a.exe` and `a.txt`.
        assert_eq!(kind("a.exe. ."), Kind::Program);
        assert_eq!(kind("a.txt "), Kind::Odd);
        assert_eq!(kind("a."), Kind::Odd);
    }
}

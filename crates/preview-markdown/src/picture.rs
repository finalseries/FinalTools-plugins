//! Where a picture of a document is, by what is written alone. Only one that is beside the document can be shown, and
//! nothing is looked for of any other.

use lang::tr;
use safe_read::location::own_name;

use crate::decoded;

/// Why a picture is not even looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It is on the web.
    Web,
    /// It is not said from the document's folder on, leads out of it, or has a name in it that no file has.
    NotAllowed,
}

impl Refused {
    pub fn text(self) -> &'static str {
        match self {
            Refused::Web => tr!("外部图片不会加载", "Web images aren’t loaded"),
            Refused::NotAllowed => tr!(
                "图片的位置不允许，没有读取",
                "Images from this location aren’t loaded"
            ),
        }
    }
}

/// The names that lead from the document's folder to the picture `at`, for [`safe_read::worker::Input::beside`], which sees
/// to it that they lead nowhere else.
pub fn names(at: &str) -> Result<Vec<String>, Refused> {
    // Once: what is still encoded then is a name's own.
    let at = String::from_utf8(decoded(at)).map_err(|_| Refused::NotAllowed)?;
    let starts = |with: &str| {
        let start = at.get(..with.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(with))
    };
    if starts("http:") || starts("https:") || starts("//") {
        return Err(Refused::Web);
    }
    let is_whole = at.starts_with(['/', '\\']) || at.contains(':');
    if is_whole || at.ends_with(['/', '\\']) {
        return Err(Refused::NotAllowed);
    }
    let names = at
        .split(['/', '\\'])
        .filter(|name| !matches!(*name, "" | "."));
    let names: Option<Vec<_>> = names
        .map(|name| own_name(name).map(|_| name.to_owned()))
        .collect();
    names
        .filter(|names| !names.is_empty())
        .ok_or(Refused::NotAllowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_beside_the_document_is_named_from_there() {
        for (at, is) in [
            ("a.png", &["a.png"][..]),
            ("./a.png", &["a.png"]),
            ("img/a b.png", &["img", "a b.png"]),
            (r"img\sub/A.PNG", &["img", "sub", "A.PNG"]),
            ("img//a.png", &["img", "a.png"]),
            ("%E5%9C%96/a%20b.png", &["圖", "a b.png"]),
            ("img%5Ca.png", &["img", "a.png"]),
            // Once and no more: these are names.
            ("%252e%252e/a.png", &["%2e%2e", "a.png"]),
            ("100%.png", &["100%.png"]),
            ("a.png#b", &["a.png#b"]),
        ] {
            let is: Vec<String> = is.iter().map(|name| name.to_string()).collect();
            assert_eq!(names(at), Ok(is), "{at}");
        }
    }

    #[test]
    fn one_on_the_web_is_not_loaded() {
        for at in [
            "http://a.example/a.png",
            "HTTPS://a.example/a.png",
            "https:a.png",
            "//a.example/a.png",
            "//server/share/a.png",
            "https%3A//a.example/a.png",
            "%2F%2Fa.example/a.png",
        ] {
            assert_eq!(names(at), Err(Refused::Web), "{at}");
        }
    }

    #[test]
    fn one_anywhere_else_is_not_looked_for() {
        for at in [
            "",
            ".",
            "/",
            "a/",
            "/a.png",
            r"\a.png",
            r"\\server\share\a.png",
            r"\/server/share/a.png",
            r"\\?\C:\a.png",
            r"\\.\PhysicalDrive0",
            "%5C%5Cserver%5Cshare%5Ca.png",
            r"C:\a.png",
            "C:/a.png",
            "C:a.png",
            "C%3Aa.png",
            "file:///C:/a.png",
            "file:a.png",
            "data:image/png;base64,AAAA",
            "ftp://a.example/a.png",
            "a.png:stream",
            "..",
            "../a.png",
            r"..\a.png",
            "a/../b.png",
            "%2e%2e/a.png",
            "..%2Fa.png",
            "..%5ca.png",
            "a.png.",
            "a.png ",
            "a.png%20",
            "a /b.png",
            "CON",
            "nul.png",
            "img/com1.png",
            "a?.png",
            "*.png",
            "a.png?raw=true",
            "a%00.png",
            "a\n.png",
            "%FF.png",
        ] {
            assert_eq!(names(at), Err(Refused::NotAllowed), "{at:?}");
        }
    }
}

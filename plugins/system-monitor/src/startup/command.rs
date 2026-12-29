//! Which file a command starts, if that is certain. Nothing is looked for or tried out (SM-REQ-706, SM-EDGE-707).

use crate::metrics::sys::plug::is_whole;

const QUOTE: u16 = b'"' as u16;

fn is_blank(unit: &u16) -> bool {
    matches!(*unit, 0x20 | 0x09)
}

/// What is behind the last dot of its name, in small letters. Empty without one: Windows would try several then.
pub fn kind(path: &[u16]) -> String {
    let path = String::from_utf16_lossy(path);
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
    kind.to_ascii_lowercase()
}

/// `command` is as Windows has it when it starts it: with what the names between `%` stand for.
pub fn program(command: &[u16]) -> Option<Vec<u16>> {
    // What is behind a 0 is not seen by Windows.
    let end = command.iter().position(|u| *u == 0);
    let command = &command[..end.unwrap_or(command.len())];
    let begin = command.iter().position(|u| !is_blank(u))?;
    let command = &command[begin..];
    let path = if command[0] == QUOTE {
        let rest = &command[1..];
        let end = rest.iter().position(|u| *u == QUOTE)?;
        if rest.get(end + 1).is_some_and(|u| !is_blank(u)) {
            return None;
        }
        &rest[..end]
    } else {
        let end = command.iter().position(is_blank);
        let first = &command[..end.unwrap_or(command.len())];
        // With a space it may be in the path, unless that has the end of a program's name before it.
        if end.is_some() && !matches!(&*kind(first), "exe" | "com" | "bat" | "cmd") {
            return None;
        }
        first
    };
    (is_whole(path) && !kind(path).is_empty()).then(|| path.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(command: &str) -> Option<String> {
        let units: Vec<u16> = command.encode_utf16().collect();
        program(&units).map(|p| String::from_utf16(&p).unwrap())
    }

    #[test]
    fn what_is_certain_is_said_and_nothing_else() {
        for (command, path) in [
            (r"C:\a\b.exe", r"C:\a\b.exe"),
            (r"C:\a\b.exe /x C:\c d\e.exe", r"C:\a\b.exe"),
            (r#"  "C:\My App\run.exe" --quiet "#, r"C:\My App\run.exe"),
            (r#""\\server\share\run.exe""#, r"\\server\share\run.exe"),
            ("C:\\a\\b.exe\0 hidden", r"C:\a\b.exe"),
            (r"C:\a\start.vbs", r"C:\a\start.vbs"),
            ("C:/a/b.exe /x", "C:/a/b.exe"),
        ] {
            assert_eq!(of(command).as_deref(), Some(path), "{command:?}");
        }
        for command in [
            "",
            "   ",
            r"C:\My App\run.exe",
            r"C:\My App\run.exe --quiet",
            r#""C:\My App\run.exe"#,
            r#""C:\a\b.exe"c"#,
            r#""C:\a\b""#,
            r"C:\a\b",
            "notepad.exe",
            r"rundll32.exe C:\a\b.dll,Run",
            r"%NoSuchThing%\a.exe",
            r"\\?\C:\a\b.exe",
            r"C:b.exe",
        ] {
            assert_eq!(of(command), None, "{command:?}");
        }
    }
}

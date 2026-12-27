//! Colours for blocks of code: comments, strings, numbers, and the words most languages share. It knows no language's
//! grammar, which is enough to read by and costs next to nothing.

use gpdoc_plugin::core::{SyntaxKind, SyntaxToken};

const WORDS: &str = " abstract and as async await begin break case catch chan class const constexpr continue crate \
    declare def default defer del delete do done elif else elsif end enum esac except explicit export extends extern \
    fi final finally fn for foreach from func function get global go goto if impl implements import in inline instanceof \
    interface internal is lambda let local loop match mod module move mut namespace new not of operator or override \
    package pass private protected pub public raise readonly ref rescue return sealed select self set sizeof static \
    struct super switch template then this throw throws trait try type typedef typeof union unless unsafe until use \
    using val var virtual void volatile when where while with yield ";
const SQL: &str = " add all alter and as asc between by case constraint create database default delete desc distinct drop \
    else end exists foreign from group having if in index inner insert into is join key left like limit not null offset \
    on or order outer primary references right select set table then union unique update values view when where with ";
const TYPES: &str = " bool boolean byte char double float i16 i32 i64 i8 int isize long number object short str string \
    u16 u32 u64 u8 unsigned usize ";
const CONSTANTS: &str = " false nil none null true undefined nan ";

/// How a language writes its comments: to the end of the line, and between two marks.
struct Comments(
    &'static [&'static str],
    Option<(&'static str, &'static str)>,
);

fn comments(language: &str) -> Option<Comments> {
    Some(match language {
        "rust" | "rs" | "c" | "h" | "cpp" | "c++" | "cc" | "hpp" | "cs" | "csharp" | "c#"
        | "java" | "js" | "javascript" | "jsx" | "ts" | "typescript" | "tsx" | "go" | "golang"
        | "kotlin" | "kt" | "swift" | "scala" | "dart" | "zig" | "json" | "jsonc" | "json5"
        | "css" | "scss" | "less" | "proto" | "glsl" | "hlsl" | "wgsl" | "groovy" | "gradle" => {
            Comments(&["//"], Some(("/*", "*/")))
        }
        "php" => Comments(&["//", "#"], Some(("/*", "*/"))),
        "python" | "py" | "sh" | "bash" | "shell" | "zsh" | "yaml" | "yml" | "toml" | "ruby"
        | "rb" | "perl" | "r" | "make" | "makefile" | "dockerfile" | "docker" | "conf"
        | "nginx" | "cmake" | "elixir" => Comments(&["#"], None),
        "powershell" | "ps1" | "pwsh" => Comments(&["#"], Some(("<#", "#>"))),
        "sql" => Comments(&["--"], Some(("/*", "*/"))),
        "lua" | "haskell" | "hs" => Comments(&["--"], None),
        "html" | "xml" | "svg" | "vue" => Comments(&[], Some(("<!--", "-->"))),
        "ini" => Comments(&[";", "#"], None),
        "bat" | "cmd" => Comments(&["rem ", "REM ", "::"], None),
        _ => return None,
    })
}

fn has(list: &str, word: &str) -> bool {
    let at = list.match_indices(word);
    let edge = |i: usize| list.as_bytes()[i] == b' ';
    !word.is_empty()
        && at
            .into_iter()
            .any(|(i, _)| i > 0 && edge(i - 1) && edge(i + word.len()))
}

/// The parts of `text` that have a colour. `info` is what stands after the fence.
pub fn colors(info: &str, text: &str) -> Vec<SyntaxToken> {
    let language = info
        .split([' ', ',', '{', ':'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let mut out = Vec::new();
    let mut add = |bytes, kind| out.push(SyntaxToken { bytes, kind });
    if language == "diff" || language == "patch" {
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            let end = at + line.len();
            match line.as_bytes()[0] {
                b'+' => add(at..end, SyntaxKind::String),
                b'-' => add(at..end, SyntaxKind::Keyword),
                b'@' => add(at..end, SyntaxKind::Comment),
                _ => {}
            }
            at = end;
        }
        return out;
    }
    let Some(Comments(lines, block)) = comments(&language) else {
        return out;
    };
    let markup = matches!(&*language, "html" | "xml" | "svg" | "vue");
    let words = if language == "sql" { SQL } else { WORDS };
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let start = at;
        if let Some(block) = block.filter(|b| rest.starts_with(b.0)) {
            let end = rest[block.0.len()..].find(block.1);
            at += end.map_or(rest.len(), |e| block.0.len() + e + block.1.len());
            add(start..at, SyntaxKind::Comment);
        } else if lines.iter().any(|l| rest.starts_with(l)) && begins(text, at) {
            at += rest.find('\n').unwrap_or(rest.len());
            add(start..at, SyntaxKind::Comment);
        } else if matches!(c, '"' | '`') || c == '\'' && is_string(&language, rest) {
            at += string(rest, c);
            add(start..at, SyntaxKind::String);
        } else if c.is_alphanumeric() || c == '_' {
            let word = rest.find(|c: char| !c.is_alphanumeric() && c != '_');
            let word = &rest[..word.unwrap_or(rest.len())];
            at += word.len();
            let after = text[at..].chars().next();
            let small = word.to_lowercase();
            let kind = if c.is_ascii_digit() || has(CONSTANTS, &small) {
                SyntaxKind::Constant
            } else if markup {
                let tag = text[..start].ends_with(['<', '/']);
                if !tag {
                    continue;
                }
                SyntaxKind::Keyword
            } else if has(words, if language == "sql" { &small } else { word }) {
                SyntaxKind::Keyword
            } else if has(TYPES, word) || c.is_uppercase() && word.contains(char::is_lowercase) {
                SyntaxKind::Type
            } else if after == Some('(') || after == Some('!') && language.starts_with('r') {
                SyntaxKind::Function
            } else {
                continue;
            };
            add(start..at, kind);
        } else {
            at += c.len_utf8();
        }
    }
    out
}

/// `#` and the like begin a comment only at the beginning of a word: not in `a#b`, nor `//` in an address.
fn begins(text: &str, at: usize) -> bool {
    !text[..at].ends_with(|c: char| c.is_alphanumeric() || matches!(c, ':' | '$' | '&'))
}

/// `'` also begins a lifetime in Rust, and is an apostrophe in a comment of a language not known here.
fn is_string(language: &str, rest: &str) -> bool {
    // Stop at the next quote or newline. Finding the line end first rescans it for every string.
    let tail = &rest[1..];
    match language {
        "rust" | "rs" => {
            tail.starts_with('\\') || tail.chars().take_while(|&c| c != '\n').nth(1) == Some('\'')
        }
        _ => tail.bytes().take_while(|&b| b != b'\n').any(|b| b == b'\''),
    }
}

/// How long the string at the beginning of `rest` is. One in `"` ends with its line at the latest.
fn string(rest: &str, quote: char) -> usize {
    let triple: String = std::iter::repeat_n(quote, 3).collect();
    if quote != '`' && rest.starts_with(&triple) {
        return rest[3..].find(&triple).map_or(rest.len(), |e| e + 6);
    }
    let mut skip = false;
    for (i, c) in rest.char_indices().skip(1) {
        match c {
            _ if skip => skip = false,
            '\\' => skip = true,
            '\n' if quote != '`' => return i,
            _ if c == quote => return i + 1,
            _ => {}
        }
    }
    rest.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(language: &str, text: &str) -> String {
        let all = colors(language, text);
        assert!(all.windows(2).all(|w| w[0].bytes.end <= w[1].bytes.start));
        let one = |t: SyntaxToken| format!("{:?}:{}", t.kind, &text[t.bytes]);
        all.into_iter().map(one).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn single_quotes_match_the_whole_line_rule() {
        fn check(rest: &mut String, depth: usize) {
            let line = rest[1..].split('\n').next().unwrap();
            let character = line.starts_with('\\') || line.chars().nth(1) == Some('\'');
            for language in ["rust", "rs"] {
                assert_eq!(is_string(language, rest), character, "{language}: {rest:?}");
            }
            assert_eq!(is_string("js", rest), line.contains('\''), "{rest:?}");
            if depth > 0 {
                for c in ['a', '界', '🦀', '\'', '\\', '\r', '\n'] {
                    rest.push(c);
                    check(rest, depth - 1);
                    rest.pop();
                }
            }
        }
        check(&mut String::from("'"), 5);
    }

    #[test]
    fn single_quoted_tokens() {
        assert_eq!(
            said("rs", "&'a str, '界', '\\n', '🦀', 'static"),
            "Type:str|String:'界'|String:'\\n'|String:'🦀'|Keyword:static"
        );
        assert_eq!(
            said("js", "'open\nlet s = 'can\\'t', 'x\\'\\\ny'"),
            "Keyword:let|String:'can\\'t'|String:'x\\'\\\ny'"
        );
        assert_eq!(said("sql", "'a''b'"), "String:'a'|String:'b'");
        assert_eq!(said("py", "'''a\nb'''"), "String:'''a\nb'''");
    }

    #[test]
    fn code_has_colours() {
        assert_eq!(
            said("rust,ignore", "fn f<'a>(x: &'a str) { print!(\"a\\\"b\", 'c', 0x1f) } // 注释"),
            "Keyword:fn|Type:str|Function:print|String:\"a\\\"b\"|String:'c'|Constant:0x1f|Comment:// 注释"
        );
        assert_eq!(
            said("py", "def f(): # it's\n  return \"\"\"a\nb\"\"\" + None"),
            "Keyword:def|Function:f|Comment:# it's|Keyword:return|String:\"\"\"a\nb\"\"\"|Constant:None"
        );
        assert_eq!(
            said("sql", "SELECT a FROM 表 -- x"),
            "Keyword:SELECT|Keyword:FROM|Comment:-- x"
        );
        assert_eq!(
            said("html", "<p>for</p><!-- a"),
            "Keyword:p|Keyword:p|Comment:<!-- a"
        );
        assert_eq!(said("diff", " a\n+b\n-c"), "String:+b\n|Keyword:-c");
        assert_eq!(
            said("json", "{\"a\": [1, true]} "),
            "String:\"a\"|Constant:1|Constant:true"
        );
        assert_eq!(said("", "fn main() {}"), "");
        assert_eq!(said("js", "\"open\nlet"), "String:\"open|Keyword:let");
    }
}

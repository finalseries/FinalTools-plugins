use super::*;

/// Each part with its class: `w`, `t`, `n`, `0`, `a` and `g`, in the order they are declared in.
fn parts(extension: &str, text: &str) -> Vec<String> {
    let spans = colour(text, Lang::of(extension).unwrap());
    let sign = |class| match class {
        Class::Word => 'w',
        Class::Text => 't',
        Class::Note => 'n',
        Class::Number => '0',
        Class::Name => 'a',
        Class::Gone => 'g',
    };
    let part = |s: &Span| {
        format!(
            "{}{}",
            sign(s.class),
            &text[s.start as usize..s.end as usize]
        )
    };
    spans.iter().map(part).collect()
}

#[track_caller]
fn check(extension: &str, text: &str, parts_are: &[&str]) {
    assert_eq!(parts(extension, text), parts_are, "{extension}: {text}");
}

#[test]
fn words_strings_and_comments_are_told_apart() {
    check(
        "c",
        "#include <a.h>\nint x = 0x1F; // 'n\n/* a\n */ char *s = \"a\\\"//b\";",
        &[
            "w#include",
            "t<a.h>",
            "wint",
            "00x1F",
            "n// 'n",
            "n/* a\n */",
            "wchar",
            "t\"a\\\"//b\"",
        ],
    );
    check(
        "cpp",
        "auto r = R\"x(a)\" \")x\"; 1'000",
        &["wauto", "tR\"x(a)\" \")x\"", "01'000"],
    );
    check(
        "cs",
        "#region a\nvar p = @\"C:\\\"; // x",
        &["w#region", "wvar", "t@\"C:\\\"", "n// x"],
    );
    check(
        "java",
        "class A { String s = \"\"\"\n \"a\" \"\"\"; }",
        &["wclass", "t\"\"\"\n \"a\" \"\"\""],
    );
    check(
        "kt",
        "/* a /* b */ c */ val x = 1",
        &["n/* a /* b */ c */", "wval", "01"],
    );
    check(
        "swift",
        "@State let a = \"b\" // c",
        &["a@State", "wlet", "t\"b\"", "n// c"],
    );
    check("go", "func a() { `b\n\"c` }", &["wfunc", "t`b\n\"c`"]);
    check(
        "py",
        "@a\ndef f(): # x\n  return rb'\\'' + \"\"\"a\n'b\"\"\"",
        &[
            "a@a",
            "wdef",
            "n# x",
            "wreturn",
            "trb'\\''",
            "t\"\"\"a\n'b\"\"\"",
        ],
    );
    check(
        "lua",
        "--[[ a\n]] local s = [=[ ]] ]=] -- b",
        &["n--[[ a\n]]", "wlocal", "t[=[ ]] ]=]", "n-- b"],
    );
    check("r", "is.na <- TRUE # a", &["wTRUE", "n# a"]);
    check(
        "sql",
        "SELECT 'it''s' FROM a -- b",
        &["wSELECT", "t'it''s'", "wFROM", "n-- b"],
    );
    check("dart", "var a = r'\\'; // b", &["wvar", "tr'\\'", "n// b"]);
    check(
        "json",
        "{\"a\" : [1.5e-3, \"b\", null]}",
        &["a\"a\"", "01.5e-3", "t\"b\"", "wnull"],
    );
}

#[test]
fn what_only_one_language_has() {
    check(
        "rs",
        "fn a<'a>(b: &'a str) { 'x'; '\\''; b'\"'; r#\"a\"b\"#; } // c",
        &[
            "wfn",
            "a'a",
            "a'a",
            "wstr",
            "t'x'",
            "t'\\''",
            "tb'\"'",
            "tr#\"a\"b\"#",
            "n// c",
        ],
    );
    check(
        "js",
        "return /a[/]b/g.test(x) / 2 / y",
        &["wreturn", "t/a[/]b/g", "02"],
    );
    check(
        "ts",
        "`a${ {b: `c`} }d` // e",
        &["t`a", "t`c`", "td`", "n// e"],
    );
    check(
        "rb",
        "=begin\n a\n=end\n@a = <<~EOS\n  \"b\n  EOS\ndefined? c",
        &["n=begin\n a\n=end", "a@a", "t  \"b\n", "wdefined?"],
    );
    check(
        "sh",
        "if [ $# -gt 1 ]; then # a\ncat <<'EOF' >b\nit's\nEOF\necho ${c#d} \"e\nf\"",
        &[
            "wif",
            "01",
            "wthen",
            "n# a",
            "t\'EOF\'",
            "tit\'s\n",
            "wecho",
            "a${c#d}",
            "t\"e\nf\"",
        ],
    );
    // A shift, and no text that begins in the next line.
    check("sh", "$((1<<n))\nif", &["01", "wif"]);
    check(
        "ps1",
        "Get-Item $a -eq 'b''c' <# d\n#> `\nIF",
        &["a$a", "w-eq", "t'b''c'", "n<# d\n#>", "wIF"],
    );
    check(
        "bat",
        "@echo off\r\nrem a\r\n:b\r\nset x=%~dp0%PATH%\r\nIF \"%1\"==\"\" goto b",
        &[
            "wecho",
            "nrem a",
            "a:b",
            "wset",
            "a%~dp0%PATH%",
            "wIF",
            "t\"%1\"",
            "t\"\"",
            "wgoto",
        ],
    );
    check(
        "toml",
        "[a.b]\nc-d = 'e' # f\n\"g\" = 1",
        &["a[a.b]", "ac-d ", "t'e'", "n# f", "a\"g\"", "01"],
    );
    check(
        "ini",
        "; a\n[b]\nc = 1\nd=true\ne: \"f\"\ng=h",
        &[
            "n; a", "a[b]", "ac", "01", "ad", "wtrue", "ae", "t\"f\"", "ag",
        ],
    );
    check(
        "yaml",
        "---\n- a: 1 # b\n  'c': http://d#e\n  f: [on, \"g\"]\n",
        &["w---", "aa", "01", "n# b", "a'c'", "af", "won", "t\"g\""],
    );
    check(
        "css",
        "a:hover { color : #fff; width:10px /* b */ }\n@media c {}",
        &["acolor", "0#fff", "awidth", "010px", "n/* b */", "w@media"],
    );
    check(
        "scss",
        ".a { $b: 1; &:hover { a:hover { c: d } } } // e",
        &["a$b", "01", "ac", "n// e"],
    );
    check(
        "md",
        "# a\n- b `c` <!-- d\nd --> e\n```\n# f\n```\n> g\n1. h",
        &[
            "a# a",
            "w-",
            "t`c`",
            "n<!-- d\nd -->",
            "t```",
            "t# f",
            "t```",
            "n> g",
            "w1.",
        ],
    );
    check(
        "diff",
        "--- a\n+++ b\n@@ -1 +1 @@\n--- c\n+d\n e\n--- f\n+++ g\n",
        &[
            "a--- a",
            "a+++ b",
            "w@@ -1 +1 @@",
            "g--- c",
            "t+d",
            "a--- f",
            "a+++ g",
        ],
    );
}

#[test]
fn one_language_is_in_another() {
    check(
        "xml",
        "<?xml?><a b=\"<\">c</a><!-- <d> --><![CDATA[<e>]]>",
        &[
            "n<?xml?>",
            "a<a",
            "wb",
            "t\"<\"",
            "a></a>",
            "n<!-- <d> -->",
            "t<![CDATA[<e>]]>",
        ]
        .iter()
        .flat_map(|s| {
            if *s == "a></a>" {
                vec!["a>", "a</a>"]
            } else {
                vec![*s]
            }
        })
        .collect::<Vec<_>>(),
    );
    check(
        "html",
        "<style>a { b: 1 }</style><SCRIPT>if (1<2) '</p>'</SCRIPT>if",
        &[
            "a<style>",
            "ab",
            "01",
            "a</style>",
            "a<SCRIPT>",
            "wif",
            "01",
            "02",
            "t'</p>'",
            "a</SCRIPT>",
        ]
        .iter()
        .flat_map(|s| {
            if *s == "a</style>" {
                vec!["a</style><SCRIPT>"]
            } else if *s == "a<SCRIPT>" {
                vec![]
            } else {
                vec![*s]
            }
        })
        .collect::<Vec<_>>(),
    );
    check(
        "php",
        "<p><?php echo $a; // b ?></p><?= 'c' ?>",
        &[
            "a<p>", "w<?php", "wecho", "a$a", "n// b ", "w?>", "a</p>", "w<?=", "t'c'", "w?>",
        ],
    );
}

const ALL: [&str; 41] = [
    "c", "h", "cpp", "hpp", "cs", "java", "kt", "swift", "go", "rs", "py", "rb", "php", "js",
    "mjs", "jsx", "ts", "tsx", "css", "scss", "html", "htm", "xml", "svg", "json", "yaml", "yml",
    "toml", "ini", "cfg", "conf", "sql", "sh", "ps1", "bat", "cmd", "lua", "r", "dart", "diff",
    "md",
];

/// Whatever a file holds: the colours are in order, and where characters begin and end.
#[test]
fn anything_can_be_coloured() {
    let bits = [
        "\"",
        "'",
        "`",
        "\\",
        "\n",
        "\r\n",
        " ",
        "/",
        "*",
        "//",
        "/*",
        "*/",
        "#",
        "-",
        "--",
        "[",
        "]",
        "[[",
        "]]",
        "{",
        "}",
        "$",
        "${",
        "<",
        ">",
        "<?php",
        "?>",
        "<script>",
        "</script>",
        "<style>",
        "<!--",
        "-->",
        "=",
        ":",
        "@",
        "%",
        "!",
        "~",
        "a",
        "R\"",
        "r#\"",
        "b'",
        "é",
        "中",
        "😀",
        "0",
        "1.",
        "e+",
        "<<",
        "EOF",
        "```",
        "+",
        "\t",
        "\u{FFFD}",
        ";",
        "=begin",
    ];
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    for extension in ALL {
        let lang = Lang::of(extension).unwrap();
        for _ in 0..1_500 {
            let text: String = (0..next() % 40)
                .map(|_| bits[next() % bits.len()])
                .collect();
            let mut before = 0;
            for span in colour(&text, lang) {
                let (start, end) = (span.start as usize, span.end as usize);
                assert!(before <= start && start < end, "{extension}: {text:?}");
                assert!(text.get(start..end).is_some(), "{extension}: {text:?}");
                before = end;
            }
        }
    }
}

#[test]
fn a_script_is_one_by_its_type_and_ends_with_its_tag() {
    let has = |text: &str| parts("html", text).contains(&"wconst".to_string());
    for kind in [
        "",
        " type=module",
        " TYPE='application/javascript'",
        " type = \"text/javascript; a\"",
        " src='a'",
        " type=module\u{C}defer",
        " type=text/javascript1.5",
        " type=text/jscript",
        " type=application/typescript",
        " type=text/x-typescript",
        " type=application/jsx",
    ] {
        assert!(has(&format!("<script{kind}>const a</script>")), "{kind}");
    }
    for kind in ["application/ld+json", "text/template", "importmap"] {
        assert!(
            !has(&format!("<script type=\"{kind}\">const a</script>")),
            "{kind}"
        );
    }
    assert!(has("<script>'</scripture>'; const a</script>"));
    assert!(!has("<script>a</script >const"));
}

#[test]
fn a_pattern_may_be_first_in_a_string() {
    check(
        "js",
        "`${/[}]/.test(x) ? true : 1}`",
        &["t`", "t/[}]/", "wtrue", "01", "t`"],
    );
    check("js", "`a` / 2 / b", &["t`a`", "02"]);
}

#[test]
fn code_in_a_line_ends_with_as_many_signs() {
    check("md", "a `b ``c` d`` e", &["t`b ``c`"]);
    check("md", "``a ` b`` `c", &["t``a ` b``"]);
    check("md", r"a \``b`", &["t`b`"]);
    check("md", r"\`a` `b\`", &["t` `"]);
    check("md", r"`a\` b \\`c`", &[r"t`a\`", "t`c`"]);
}

/// Nothing in a file has it take more than so many times as long as another of its size.
#[test]
fn no_text_takes_long() {
    let bits = [
        "\"",
        "'a' ",
        "`",
        "${",
        "`${",
        "/*",
        "/[",
        "<",
        "<<A\n",
        "<script>",
        "<script><?",
        "<?php $a = <<<EOF\n?>\n",
        "<script type='",
        "<a b=\"",
        "[",
        "[=",
        "r#",
        "R\"(",
        "$",
        "a:",
        "- ",
        "<!--",
        "`a``b",
        "x\n",
        "@\"",
        "<#",
        "{",
        "%a",
        "a ",
        "1 ",
        "é",
    ];
    let falling: String = (1..440)
        .rev()
        .map(|n| "a".to_string() + &"`".repeat(n))
        .collect();
    let since = std::time::Instant::now();
    assert!(colour(&falling, Lang::Markdown).is_empty());
    assert!(since.elapsed() < std::time::Duration::from_millis(500));
    // Many times this is still soon enough, and a computer that has a lot to do is not taken for an error.
    let most = std::time::Duration::from_secs(4);
    for extension in [
        "c", "rs", "py", "rb", "php", "js", "scss", "html", "yaml", "toml", "sh", "ps1", "bat",
        "lua", "md",
    ] {
        let lang = Lang::of(extension).unwrap();
        for bit in bits {
            let text = bit.repeat((100 << 10) / bit.len());
            let since = std::time::Instant::now();
            colour(&text, lang);
            assert!(
                since.elapsed() < most,
                "{extension}: {bit:?} {:?}",
                since.elapsed()
            );
        }
    }
}

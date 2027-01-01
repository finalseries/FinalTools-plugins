//! No text of a plug-in is in Chinese alone. It reads the sources: a literal with Chinese in it is the first of a pair,
//! `tr!("中文", "English")`, and the second of a pair has none.
//!
//! What is no text of the interface, such as a word a person may type or the data of a table, says why it is in one
//! language: `// One language: what is typed.` on its line or the line above holds for that statement's lines up to the
//! next blank line, and `//! One language: …` at the top of a file for all of it. Tests are passed over.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use proc_macro2::{Delimiter, LineColumn, Span, TokenStream, TokenTree};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, Lit, Meta, Stmt, Token};

const REASON: &str = "One language: ";

/// The plug-ins without English yet. One is looked at all the same once it has its first pair.
const NOT_YET: [&str; 24] = [
    "aiquota",
    "convert",
    "currency",
    "dictionary",
    "disk-health",
    "disk-space",
    "display",
    "editor",
    "gemini",
    "history",
    "homeassistant",
    "imagegen",
    "input-check",
    "localsend",
    "media-editor",
    "netspeed",
    "preview",
    "quick-ring",
    "retro",
    "roon",
    "sendlink",
    "storyboard",
    "system-monitor",
    "tinyimg",
];

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// An identifier, a number or one mark.
    Plain(String),
    /// A string, or a character.
    Text(String),
}

/// What a source has that is there outside of tests.
struct Read {
    /// Each with its line.
    tokens: Vec<(usize, Token)>,
    /// The lines that are in one language for a reason.
    excused: HashSet<usize>,
    /// All of it is.
    whole: bool,
    modules: Vec<Module>,
    imports: bool,
}

/// A module in a file of its own, where a source says there is one.
struct Module {
    /// From the folder of the source, or with `nested` from the folder its modules are in.
    path: PathBuf,
    nested: bool,
    /// Its path was written out.
    told: bool,
    /// It is only there in tests.
    tests: bool,
}

fn read(source: &str) -> syn::Result<Read> {
    let file = syn::parse_file(source)?;
    let mut seen = Seen {
        tests: file.attrs.iter().any(of_tests),
        ..Seen::default()
    };
    seen.visit_file(&file);
    let docs = file.attrs.iter().filter(|a| a.path().is_ident("doc"));
    let whole = docs
        .filter_map(|a| written(&a.meta))
        .any(|d| d.contains(REASON));
    let (mut tokens, mut literals) = (Vec::new(), Vec::new());
    if !seen.tests {
        flatten(source.parse()?, &seen.hidden, &mut tokens, &mut literals);
    }
    let mut excused = HashSet::new();
    let lines: Vec<&str> = source.lines().collect();
    for (n, line) in lines.iter().enumerate() {
        let Some(at) = line.find(REASON).filter(|at| line[..*at].contains("//")) else {
            continue;
        };
        let at = LineColumn {
            line: n + 1,
            column: line[..at].chars().count(),
        };
        if literals.iter().chain(&seen.hidden).any(|l| l.contains(&at)) {
            continue;
        }
        let rest = lines[n..].iter().take_while(|l| !l.trim().is_empty());
        excused.extend(rest.enumerate().map(|(more, _)| n + 1 + more));
    }
    Ok(Read {
        tokens,
        excused,
        whole,
        modules: seen.modules,
        imports: seen.imports,
    })
}

fn place(span: Span) -> Range<LineColumn> {
    span.start()..span.end()
}

/// The text in `name = "text"`.
fn written(meta: &Meta) -> Option<String> {
    let Meta::NameValue(pair) = meta else {
        return None;
    };
    let Expr::Lit(text) = &pair.value else {
        return None;
    };
    match &text.lit {
        Lit::Str(text) => Some(text.value()),
        _ => None,
    }
}

/// Whether what has this attribute is only there in tests: `#[test]`, and a `cfg` that asks for `test`.
fn of_tests(attribute: &Attribute) -> bool {
    fn asks(meta: &Meta) -> bool {
        let Meta::List(list) = meta else {
            return meta.path().is_ident("test");
        };
        let within = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(within) = list.parse_args_with(within) else {
            return false;
        };
        if list.path.is_ident("any") {
            !within.is_empty() && within.iter().all(asks)
        } else {
            (list.path.is_ident("all") || list.path.is_ident("cfg")) && within.iter().any(asks)
        }
    }
    let path = attribute.path();
    path.segments.last().is_some_and(|s| s.ident == "test")
        || path.is_ident("cfg") && asks(&attribute.meta)
}

/// Goes through a source for its modules, and for what is only there in tests.
#[derive(Default)]
struct Seen {
    tests: bool,
    /// The modules within the file that it is in, each with whether its path was written out.
    within: Vec<(String, bool)>,
    hidden: Vec<Range<LineColumn>>,
    modules: Vec<Module>,
    /// `lang` is there by another name, or for its macros.
    imports: bool,
}

macro_rules! without_tests {
    ($($visit:ident: $node:ident,)*) => {$(
        fn $visit(&mut self, node: &'a syn::$node) {
            let before = self.tests;
            if node.attrs.iter().any(of_tests) {
                self.hidden.push(place(node.span()));
                self.tests = true;
            }
            visit::$visit(self, node);
            self.tests = before;
        }
    )*};
}

impl<'a> Visit<'a> for Seen {
    fn visit_item_mod(&mut self, node: &'a syn::ItemMod) {
        let before = self.tests;
        if node.attrs.iter().any(of_tests) {
            self.hidden.push(place(node.span()));
            self.tests = true;
        }
        let told = node.attrs.iter().find(|a| a.path().is_ident("path"));
        let told = told.and_then(|a| written(&a.meta));
        let (is_told, name) = (
            told.is_some(),
            told.unwrap_or(node.ident.unraw().to_string()),
        );
        if node.content.is_some() {
            self.within.push((name, is_told));
            visit::visit_item_mod(self, node);
            self.within.pop();
        } else {
            let folder: PathBuf = self.within.iter().map(|(name, _)| name).collect();
            self.modules.push(Module {
                nested: !self.within.first().map_or(is_told, |(_, told)| *told),
                told: is_told,
                path: folder.join(name),
                tests: self.tests,
            });
        }
        self.tests = before;
    }

    without_tests! {
        visit_item_const: ItemConst,
        visit_item_enum: ItemEnum,
        visit_item_fn: ItemFn,
        visit_item_foreign_mod: ItemForeignMod,
        visit_item_impl: ItemImpl,
        visit_item_macro: ItemMacro,
        visit_item_static: ItemStatic,
        visit_item_struct: ItemStruct,
        visit_item_trait: ItemTrait,
        visit_item_type: ItemType,
        visit_item_union: ItemUnion,
        visit_item_use: ItemUse,
        visit_impl_item_const: ImplItemConst,
        visit_impl_item_fn: ImplItemFn,
        visit_impl_item_macro: ImplItemMacro,
        visit_impl_item_type: ImplItemType,
        visit_trait_item_const: TraitItemConst,
        visit_trait_item_fn: TraitItemFn,
        visit_trait_item_macro: TraitItemMacro,
        visit_trait_item_type: TraitItemType,
        visit_field: Field,
        visit_variant: Variant,
        visit_arm: Arm,
        visit_field_value: FieldValue,
        visit_local: Local,
        visit_field_pat: FieldPat,
        visit_stmt_macro: StmtMacro,
    }

    /// What is within a path is of another module, whatever its name.
    fn visit_use_path(&mut self, _: &'a syn::UsePath) {}

    fn visit_use_rename(&mut self, node: &'a syn::UseRename) {
        self.imports |= node.ident == "lang" && !self.tests;
    }

    fn visit_item_extern_crate(&mut self, node: &'a syn::ItemExternCrate) {
        let tests = self.tests || node.attrs.iter().any(of_tests);
        self.imports |= node.ident == "lang" && !tests;
    }

    fn visit_expr(&mut self, node: &'a Expr) {
        let before = self.tests;
        // Else all around it is, and was looked at.
        if !before && attributes(node).iter().any(of_tests) {
            self.hidden.push(place(node.span()));
            self.tests = true;
        }
        visit::visit_expr(self, node);
        self.tests = before;
    }

    fn visit_stmt(&mut self, node: &'a Stmt) {
        let before = self.tests;
        // What is before a statement is of all of it, but is kept with the first part of `a = b` and `a + b`.
        if let Stmt::Expr(whole, _) = node {
            let mut first = whole;
            while let Some(left) = match first {
                Expr::Assign(e) => Some(&e.left),
                Expr::Binary(e) => Some(&e.left),
                Expr::Cast(e) => Some(&e.expr),
                _ => None,
            } {
                first = left;
            }
            if attributes(first).iter().any(of_tests) {
                self.hidden.push(place(node.span()));
                self.tests = true;
            }
        }
        visit::visit_stmt(self, node);
        self.tests = before;
    }
}

macro_rules! attributes {
    ($node:ident: $($kind:ident)*) => {
        match $node {
            $(Expr::$kind(e) => &e.attrs,)*
            _ => &[],
        }
    };
}

fn attributes(node: &Expr) -> &[Attribute] {
    attributes!(node: Array Assign Async Await Binary Block Break Call Cast Closure Const Continue Field ForLoop Group If Index
        Infer Let Lit Loop Macro Match MethodCall Paren Path Range RawAddr Reference Repeat Return Struct Try TryBlock Tuple
        Unary Unsafe While Yield)
}

/// Every token that is not `hidden`, one after the other, and where the texts are.
fn flatten(
    stream: TokenStream,
    hidden: &[Range<LineColumn>],
    out: &mut Vec<(usize, Token)>,
    literals: &mut Vec<Range<LineColumn>>,
) {
    let mut trees = stream.into_iter().peekable();
    while let Some(tree) = trees.next() {
        let at = place(tree.span());
        let line = at.start.line;
        if hidden.iter().any(|h| h.contains(&at.start)) {
            continue;
        }
        match tree {
            TokenTree::Group(group) => {
                // A macro may be called with any of the three.
                let called = out.len().checked_sub(2).is_some_and(|i| {
                    matches!(plain(out, i), "tr" | "trf") && plain(out, i + 1) == "!"
                });
                let (open, close) = match group.delimiter() {
                    _ if called => ("(", ")"),
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                out.push((line, Token::Plain(open.into())));
                flatten(group.stream(), hidden, out, literals);
                let line = group.span_close().start().line;
                out.push((line, Token::Plain(close.into())));
            }
            TokenTree::Literal(literal) => {
                literals.push(at);
                out.push((
                    line,
                    match Lit::new(literal) {
                        Lit::Str(s) => Token::Text(s.value()),
                        Lit::Char(c) => Token::Text(c.value().into()),
                        Lit::CStr(s) => Token::Text(s.value().to_string_lossy().into()),
                        _ => Token::Plain("0".into()),
                    },
                ));
            }
            TokenTree::Punct(mark) if mark.as_char() == '#' => {
                // A comment for the documentation is an attribute too, and in the same place as its mark.
                trees.next_if(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == '!'));
                let doc = |t: &TokenTree| {
                    let TokenTree::Group(g) = t else { return false };
                    let first = g.stream().into_iter().next();
                    matches!(first, Some(TokenTree::Ident(i)) if i == "doc")
                };
                match trees.next_if(doc).map(|t| place(t.span())) {
                    Some(written) if written != at => literals.push(written),
                    Some(_) => {}
                    None => out.push((line, Token::Plain("#".into()))),
                }
            }
            TokenTree::Ident(name) => out.push((line, Token::Plain(name.unraw().to_string()))),
            other => out.push((line, Token::Plain(other.to_string()))),
        }
    }
}

fn plain(tokens: &[(usize, Token)], at: usize) -> &str {
    match tokens.get(at) {
        Some((_, Token::Plain(p))) => p,
        _ => "",
    }
}

/// What begins a pair, as the tokens before its first text. In the last two its English is not what comes next, or may be
/// what its compiler has not looked at.
const BEGINS: [&[&str]; 5] = [
    &["tr", "!", "("],
    &["trf", "!", "("],
    &["Text", ":", ":", "new", "("],
    &["trf", "!", "(", "zh", ":", "("],
    &["Word", ":", ":", "new", "("],
];

/// Whether the tokens before `at` are these.
fn follows(tokens: &[(usize, Token)], at: usize, begin: &[&str]) -> bool {
    at >= begin.len()
        && begin
            .iter()
            .enumerate()
            .all(|(i, t)| plain(tokens, at - begin.len() + i) == *t)
}

/// Whether the text at `at` is the first of `lang.say("中文", "English")`, each of which may be a `format!`. Other things are
/// said as well, `bar.say("中文", cx)`, so there has to be a second text, and something in it.
fn is_said_in_two(tokens: &[(usize, Token)], at: usize) -> bool {
    let mut next = at + 1;
    if follows(tokens, at, &[".", "say", "(", "format", "!", "("]) {
        let mut deep = 1;
        while deep > 0 && next < tokens.len() {
            match plain(tokens, next) {
                "(" | "[" | "{" => deep += 1,
                ")" | "]" | "}" => deep -= 1,
                _ => {}
            }
            next += 1;
        }
    } else if !follows(tokens, at, &[".", "say", "("]) {
        return false;
    }
    let second = next
        + if plain(tokens, next + 1) == "format" {
            4
        } else {
            1
        };
    let (Some((_, Token::Text(zh))), Some((_, Token::Text(en)))) =
        (tokens.get(at), tokens.get(second))
    else {
        return false;
    };
    plain(tokens, next) == "," && lang::is_pair(zh, en)
}

/// Every literal that is off, with its line and what is wrong.
fn faults(read: &Read) -> Vec<(usize, String)> {
    let (tokens, mut out) = (&read.tokens[..], Vec::new());
    if read.whole {
        return out;
    }
    let begins =
        |at: usize| BEGINS.iter().any(|b| follows(tokens, at, b)) || is_said_in_two(tokens, at);
    for (at, (line, token)) in tokens.iter().enumerate() {
        let Token::Text(text) = token else { continue };
        // Only a constant one has its compiler look at this.
        if BEGINS[..3].iter().any(|b| follows(tokens, at, b)) && plain(tokens, at + 1) == "," {
            if let Some((_, Token::Text(en))) = tokens.get(at + 2) {
                if !lang::is_pair(text, en) {
                    out.push((*line, format!("{text:?} is {en:?}")));
                }
            }
        }
        // A blank is compared with, not read: the wide space, and a filler that shows nothing.
        let shown = text.chars().any(|c| !c.is_whitespace() && c != '\u{ffa0}');
        if !shown || !lang::has_chinese(text) || read.excused.contains(line) || begins(at) {
            continue;
        }
        // An end of `'一'..='鿿'` is compared with too.
        let plain_at = |by: isize| at.checked_add_signed(by).map_or("", |i| plain(tokens, i));
        if plain_at(1) == "." && plain_at(2) == "."
            || plain_at(-1) == "=" && plain_at(-2) == "." && plain_at(-3) == "."
        {
            continue;
        }
        // NAME = "中文", "English";
        let word = at >= 2
            && plain(tokens, at - 1) == "="
            && plain(tokens, at + 1) == ","
            && matches!(tokens.get(at + 2), Some((_, Token::Text(_))))
            && plain(tokens, at + 3) == ";";
        if !word {
            out.push((*line, text.clone()));
        }
    }
    out
}

fn sources(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(all) = std::fs::read_dir(folder) else {
        return;
    };
    for path in all.flatten().map(|e| e.path()) {
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The sources of a crate.
fn of_crate(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    sources(&folder.join("src"), &mut files);
    files.sort();
    files
        .into_iter()
        .map(|f| {
            let source = std::fs::read_to_string(&f).unwrap();
            (f, source)
        })
        .collect()
}

/// Whether a crate is to have all its texts in both languages, also before its first pair. One of those without English yet
/// is, from when its `plugin.json` has an English name on.
fn must(group: &str, name: &str, manifest: &str) -> bool {
    // Within a text there would be a backslash before the mark.
    let manifest: String = manifest.split_whitespace().collect();
    group == "plugins" && (!NOT_YET.contains(&name) || manifest.contains("\"en\":{"))
}

/// The path without its `..`, as [`sources`] finds the same file.
fn straight(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        if part != Component::ParentDir || !out.pop() {
            out.push(part);
        }
    }
    out
}

/// The faults of a crate with these `files`. Unless it `must` have English, nothing for one that has nothing of `lang` yet.
fn look(files: Vec<(PathBuf, String)>, must: bool) -> Vec<String> {
    let files: BTreeMap<PathBuf, String> = files.into_iter().collect();
    // Not worth a closer look.
    let names = |s: &String| s.contains("lang");
    if !must && !files.values().any(names) {
        return Vec::new();
    }
    // Each that was looked at, with whether that was for tests alone.
    let mut seen: BTreeMap<PathBuf, (bool, Read)> = BTreeMap::new();
    // Elsewhere a file with such a name is a module as any other.
    let is_root = |f: &Path| {
        let in_bin = |f: Option<&Path>| f.is_some_and(|f| f.ends_with("src/bin"));
        let beside = f.parent();
        f.ends_with("src/lib.rs")
            || f.ends_with("src/main.rs")
            || in_bin(beside)
            || f.ends_with("main.rs") && in_bin(beside.and_then(Path::parent))
    };
    let roots = files.keys().filter(|f| is_root(f));
    let mut next: Vec<_> = roots.map(|f| (f.clone(), false, false)).collect();
    loop {
        // Last those that nothing names.
        let other = || files.keys().find(|f| !seen.contains_key(*f));
        let other = || other().map(|f| (f.clone(), false, false));
        let Some((file, tests, folder_of_its_own)) = next.pop().or_else(other) else {
            break;
        };
        if seen.get(&file).is_some_and(|(before, _)| !before || tests) {
            continue;
        }
        let source = match files.get(&file) {
            Some(source) => source.clone(),
            None => match std::fs::read_to_string(&file) {
                Ok(source) => source,
                // Of a module that is not compiled.
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => panic!("{}: {e}", file.display()),
            },
        };
        let mut read = read(&source).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let own = folder_of_its_own || is_root(&file) || file.ends_with("mod.rs");
        let beside = file.parent().unwrap();
        for module in std::mem::take(&mut read.modules) {
            let within = match module.nested && !own {
                true => file.with_extension(""),
                false => beside.to_path_buf(),
            };
            let path = straight(&within.join(&module.path));
            let path = if module.told {
                path
            } else {
                let [one, other] = [path.with_extension("rs"), path.join("mod.rs")];
                // One that is outside of `src` is not among them.
                if files.contains_key(&other) || other.exists() {
                    other
                } else {
                    one
                }
            };
            next.push((path, tests || module.tests, module.told));
        }
        seen.insert(file, (tests, read));
    }
    let all: Vec<_> = seen
        .into_iter()
        .filter_map(|(file, (tests, read))| (!tests).then_some((file, read)))
        .collect();
    let begun = all.iter().any(|(_, r)| {
        // `a::lang::` is a module of `a`. After any other keyword, as in `use ::lang::`, it is the crate.
        let is_module = |t: &str| {
            ["crate", "self", "super"].contains(&t) || syn::parse_str::<syn::Ident>(t).is_ok()
        };
        let is_within = |at: usize| {
            let before = at.checked_sub(3).map_or("", |at| plain(&r.tokens, at));
            follows(&r.tokens, at, &[":", ":"]) && is_module(before)
        };
        let path = |at| follows(&r.tokens, at, &["lang", ":", ":"]) && !is_within(at - 3);
        r.imports || (0..=r.tokens.len()).any(path)
    });
    if !must && !begun {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (file, read) in &all {
        let of_file = |(line, text)| format!("{}:{line}: {text}", file.display());
        out.extend(faults(read).into_iter().map(of_file));
    }
    out
}

/// `LANG_CRATE=volume` looks at that one alone, also when it is one of those without English yet.
#[test]
fn no_text_is_in_chinese_alone() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let only = std::env::var("LANG_CRATE").ok();
    let mut folders = Vec::new();
    for group in ["plugins", "crates"] {
        for folder in std::fs::read_dir(root.join(group)).unwrap().flatten() {
            let name = folder.file_name().to_string_lossy().into_owned();
            // This one's own are the two words between texts.
            if name != "lang" && only.as_ref().is_none_or(|o| *o == name) {
                let manifest = std::fs::read_to_string(folder.path().join("plugin.json"));
                let must = only.is_some() || must(group, &name, &manifest.unwrap_or_default());
                folders.push((folder.path(), must));
            }
        }
    }
    assert!(!folders.is_empty(), "no such crate");
    let (next, found) = (Mutex::new(folders.into_iter()), Mutex::new(Vec::new()));
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let folder = next.lock().unwrap().next();
                let Some((folder, must)) = folder else { break };
                let faults = look(of_crate(&folder), must);
                found.lock().unwrap().extend(faults);
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort();
    let mut said = String::new();
    for fault in &found {
        writeln!(said, "{}", fault.trim_start_matches(r"\\?\")).unwrap();
    }
    assert!(
        found.is_empty(),
        "{} texts in one language:\n{said}",
        found.len()
    );
}

#[test]
fn a_plug_in_without_any_english_is_found() {
    assert!(must("plugins", "new", "") && !must("crates", "new", ""));
    let manifest = |more: &str| format!("{{\n  \"name\": \"甲\"{more}\n}}");
    assert!(!must("plugins", NOT_YET[0], &manifest("")));
    for en in ["\"en\": {", "\"en\" : {", "\"en\"\n:\n{"] {
        let en = format!(",\n  {en} \"name\": \"A\" }}");
        assert!(must("plugins", NOT_YET[0], &manifest(&en)));
    }
    assert!(!must(
        "plugins",
        NOT_YET[0],
        &manifest(", \"description\": \"\\\"en\\\": {\"")
    ));
    let look = |sources: [&str; 2], must| {
        let files = ["src/lib.rs", "src/a.rs"].map(PathBuf::from);
        let files = files.into_iter().zip(sources.map(String::from));
        look(files.collect(), must).len()
    };
    let chinese = "fn a() { f(\"甲\") }";
    assert_eq!(look(["mod a;", chinese], true), 1);
    for begun in [
        "use lang ::tr;",
        "use lang as l;",
        "use ::lang as l;",
        "use ::lang::tr;",
        "fn b() { match ::lang::tr!(\"乙\", \"B\") { _ => {} } }",
        "fn b() -> String { return ::lang::tag().into() }",
        "use {std::fmt, lang as l};",
        "extern crate lang;",
    ] {
        assert_eq!(look([&format!("{begun} mod a;"), chinese], false), 1);
    }
    // One that may be without is looked at from its first pair on, in whichever file that is; not for an example.
    assert_eq!(look(["mod a;", chinese], false), 0);
    assert_eq!(
        look(
            [
                "use lang::tr; mod a; fn b() { tr!(\"乙\", \"B\") }",
                chinese
            ],
            false
        ),
        1
    );
    for only in [
        "// lang::tr!(\"乙\", \"B\")\nmod a;",
        "use crate::settings::lang as l; mod a;",
        "use crate::settings::lang::of; mod a;",
        "use crate::lang::of; mod a;",
        "use {std::fmt, crate::{settings::lang as l, lang as m}}; mod a;",
        "mod a; fn b(lang: &str) { tr!(\"乙\", \"B\") }",
        "mod a; fn b(lang: u8) -> usize { lang as usize }",
        "mod a; #[cfg(test)] mod tests { fn b() { lang::tr!(\"乙\", \"B\") } }",
    ] {
        assert_eq!(look([only, chinese], false), 0);
    }
}

/// The faults of a file, or of what is within a function.
fn of(source: &str) -> Vec<String> {
    let read = read(source).or_else(|_| read(&format!("fn a() {{ {source} }}")));
    let say = |(line, text)| format!("{line} {text}");
    faults(&read.unwrap()).into_iter().map(say).collect()
}

#[test]
fn the_files_of_tests_are_the_ones_of_the_module_they_are_in() {
    let found = |sources: &[(&str, &str)]| {
        let files = sources
            .iter()
            .map(|(f, s)| (PathBuf::from(f), s.to_string()));
        let found = look(files.collect(), true);
        let mut found: Vec<char> = found.iter().filter_map(|f| f.chars().last()).collect();
        found.sort();
        String::from_iter(found)
    };
    let [a, b, c] = ["甲", "乙", "丙"].map(|t| format!("fn a() {{ f(\"{t}\") }}"));
    let lib = "mod data; mod nested { fn a() {} #[cfg(test)] mod data; } #[cfg(test)] mod tests;";
    let files = [
        ("src/lib.rs", lib),
        ("src/data.rs", &a),
        ("src/nested/data.rs", &b),
    ];
    assert_eq!(found(&[&files[..], &[("src/tests.rs", &c)]].concat()), "甲");
    // Within a module of tests, and with a path that was told.
    let lib = "#[cfg(test)] mod tests { mod data; } #[cfg(test)] #[path = \"fake.rs\"] mod com; #[cfg(not(test))] mod com;";
    let files = [
        ("src/lib.rs", lib),
        ("src/tests/data.rs", &a),
        ("src/fake.rs", &b),
    ];
    assert_eq!(found(&[&files[..], &[("src/com.rs", &c)]].concat()), "丙");
    // Within one whose path was told, one whose name is a word of the language, and one that is never there.
    let lib = "#[cfg(test)] #[path = \"alt\"] mod outer { mod data; } #[cfg(test)] mod r#type; #[cfg(any())] mod none;";
    for (root, folder) in [
        ("src/lib.rs", "src/alt/data.rs"),
        ("src/a.rs", "src/alt/data.rs"),
    ] {
        let (raw, other) = match root {
            "src/lib.rs" => ("src/type.rs", "src/outer/data.rs"),
            _ => ("src/a/type.rs", "src/a/alt/data.rs"),
        };
        let files = [(root, lib), (folder, &*a), (raw, &b), (other, &c)];
        let named = ("src/lib.rs", "mod a;");
        let named = &[named][..usize::from(root != named.0)];
        assert_eq!(found(&[&files[..], named].concat()), "丙", "{root}");
    }
    // Of programs beside the first.
    let files = [
        ("src/lib.rs", ""),
        ("src/bin/one.rs", "#[cfg(test)] mod tests;"),
        ("src/bin/tests/mod.rs", &a),
        ("src/bin/two/main.rs", "#[cfg(test)] mod tests; mod b;"),
        ("src/bin/two/tests.rs", &b),
        ("src/bin/two/b.rs", &c),
    ];
    assert_eq!(found(&files), "丙");
    // By way of the folder above.
    let lib = "#[cfg(test)] #[path = \"../src/made.rs\"] mod made; mod a;";
    let files = [("src/lib.rs", lib), ("src/made.rs", &a), ("src/a.rs", &b)];
    assert_eq!(found(&files), "乙");
    // One that only has the name of a root.
    let files = [
        ("src/lib.rs", "#[cfg(test)] mod tests { mod main; } mod a;"),
        ("src/tests/main.rs", &a),
        ("src/a.rs", "mod lib;"),
        ("src/a/lib.rs", "mod b;"),
        ("src/a/lib/b.rs", &b),
    ];
    assert_eq!(found(&files), "乙");
    // Of a module that is no `mod.rs`, and one that nothing names.
    let files = [
        ("src/lib.rs", "mod a;"),
        ("src/a.rs", "mod b; #[cfg(test)] mod c;"),
    ];
    let more = [
        ("src/a/b.rs", &*a),
        ("src/a/c.rs", &b),
        ("src/alone.rs", &c),
    ];
    assert_eq!(found(&[&files[..], &more].concat()), "丙甲");
}

#[test]
fn what_is_said_is_a_pair_only_with_a_second_text() {
    assert!(of("lang.say(\"甲\", \"A\")").is_empty());
    assert!(of("lang.say(format!(\"{}甲\", f(a)), format!(\"{}\", a))").is_empty());
    assert_eq!(of("bar.say(\"甲\", cx)"), ["1 甲"]);
    assert_eq!(of("bar.say(format!(\"{}甲\", f(a)), cx)"), ["1 {}甲"]);
    assert_eq!(of("bar.say(\"甲\")"), ["1 甲"]);
    for nothing in ["\"\"", "\" \"", "format!(\" \")"] {
        assert_eq!(of(&format!("lang.say(\"甲\", {nothing})")), ["1 甲"]);
        let source = format!("lang.say(format!(\"{{}}甲\", a), {nothing})");
        assert_eq!(of(&source), ["1 {}甲"]);
    }
}

#[test]
fn what_is_found_and_what_is_not() {
    assert!(of("// 注释\n/* 注释 /* 里 */ 「 */ let a = tr!(\"甲\", \"A\");").is_empty());
    assert!(
        of("const A: Text = Text::new(\"甲\", \"A\"); trf!(zh: (\"{n} 项\"), en: (\"{n}\"))")
            .is_empty()
    );
    assert!(
        of("words! { A = \"甲\", \"A\"; } lang.say(format!(\"{a}甲\"), format!(\"{a}\"))")
            .is_empty()
    );
    assert_eq!(
        of("f(\"甲\");\nf('、'); f(r#\"a\"乙\"#); let x: &'a str = \"b\";"),
        ["1 甲", "2 、", "2 a\"乙"]
    );
    assert_eq!(
        of("tr!(\"甲\", \"A（\")"),
        ["1 A（"],
        "nor is the English in Chinese"
    );
    assert_eq!(
        of("#[cfg(test)]\nmod tests { const A: B = f(\"甲\"); }\n#[test]\nfn a() { f(\"乙\") }\nf(\"丙\")"),
        ["5 丙"]
    );
    assert_eq!(
        of("enum E { A, #[cfg(test)] B }\nfn a() { f(\"甲\") }"),
        ["2 甲"]
    );
    for only in [
        "#[cfg(test)] const A: Result<&str, &str> = Ok(\"甲\");",
        "#[cfg(test)] fn a<A, B>() { f(\"甲\") }",
        "#[cfg(all(test, target_os = \"windows\"))] fn a() { f(\"甲\") }",
        "struct A; impl A { #[cfg(test)] fn a() { f(\"甲\") } }",
        "#[gpui::test] fn a() { f(\"甲\") }",
        "fn a() { #[cfg(test)] f(\"甲\"); }",
        "fn a() { #[cfg(test)] match x { true => f(\"甲\"), false => () }; }",
        "fn a() { #[cfg(test)] { f(\"甲\") } }",
        "fn a() { #[cfg(test)] b = f(\"甲\"); }",
        "fn a() { #[cfg(test)] x.a(\"甲\")?; }",
        "fn a() { #[cfg(test)] for b in [\"甲\"] {} }",
        "fn a() { b([#[cfg(test)] \"甲\"]) }",
    ] {
        assert!(of(only).is_empty(), "{only}");
    }
    for not_only in ["not(test)", "any(test, windows)", "windows"] {
        let source = format!("#[cfg({not_only})] fn a() {{ f(\"甲\") }}");
        assert_eq!(of(&source), ["1 甲"]);
    }
    assert!(of("lang::tr![\"甲\", \"A\"]; lang::tr!{\"甲\", \"A\"}").is_empty());
    assert_eq!(
        of("// One language: typed.\nf(\"甲\",\n\"乙\");\n\nf(\"丙\")"),
        ["5 丙"]
    );
    assert_eq!(
        of("#[cfg(test)] const A: &str = \"// One language: a\";\nfn a() { f(\"甲\") }"),
        ["2 甲"],
        "nor is a text of a test a reason"
    );
    for (doc, left) in [
        ("#[doc = \"// One language: a\"]", 1),
        ("/// One language: a", 0),
    ] {
        let source = format!("{doc}\nfn a() {{ f(\"甲\") }}");
        assert_eq!(of(&source).len(), left, "{doc}");
    }
    assert_eq!(of("fn a() { A { zh: (\"甲\", 1) } }"), ["1 甲"]);
    assert!(of("trf!(zh: (\"{}共 {n} 项\", \"\\n\"), en: (\"{n} items\"))").is_empty());
    assert!(of("//! One language: data.\n\nfn a() { f(\"甲\") }").is_empty());
    assert_eq!(
        of("mod a {\n//! One language: data.\nfn a() { f(\"甲\") }\n}\n\nfn a() { f(\"乙\") }"),
        ["6 乙"]
    );
    assert_eq!(
        of("fn a() { Text::new(\"甲\", \" \"); tr!(\"\", \", \") }"),
        ["1 \"甲\" is \" \""]
    );
    // By its number too, but not where that is the text itself.
    assert_eq!(of(r#"tr!("甲", "a\u{7532}\n")"#), ["1 a甲\n"]);
    assert_eq!(of(r"f('\u{75_32}')"), ["1 甲"]);
    assert!(of(r"f('\u{3000}'); f('\u{ffa0}')").is_empty());
    assert!(of("matches!(c, '一'..='鿿' | '㐀'..='䶿')").is_empty());
    assert!(of(r##"f("\\u{7532}"); f(r"\u{7532}"); f("\u{2014}")"##).is_empty());
}

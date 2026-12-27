//! What the languages that are written in much the same way have different.

use std::collections::HashSet;

use super::Lang;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Escape {
    None,
    /// The byte after this one is one of the string.
    By(u8),
    /// The end, twice.
    Twice,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Quote {
    pub open: &'static str,
    pub close: &'static str,
    pub escape: Escape,
    /// It may go on in the next line.
    pub many: bool,
}

#[derive(Debug, Default)]
pub(super) struct Rules {
    pub lang: Option<Lang>,
    pub words: HashSet<&'static str>,
    /// However they are written.
    pub any_case: bool,
    /// A comment from there to the end of the line.
    pub line: &'static [&'static str],
    pub block: Option<(&'static str, &'static str)>,
    /// One may be in another.
    pub nests: bool,
    /// Longer ones before shorter ones that begin the same.
    pub quotes: Vec<Quote>,
    /// `/` may begin a pattern.
    pub patterns: bool,
    /// What a name may begin with besides letters, that makes it one of the language's own.
    pub sigils: &'static [u8],
    /// A string with this behind it is a key.
    pub key: Option<u8>,
}

const fn quote(open: &'static str, close: &'static str, escape: Escape, many: bool) -> Quote {
    Quote {
        open,
        close,
        escape,
        many,
    }
}

const BACK: Escape = Escape::By(b'\\');
const DOUBLE: Quote = quote("\"", "\"", BACK, false);
const SINGLE: Quote = quote("'", "'", BACK, false);
const TRIPLE: Quote = quote("\"\"\"", "\"\"\"", BACK, true);
const TRIPLE_SINGLE: Quote = quote("'''", "'''", BACK, true);

pub(super) fn of(lang: Lang) -> Rules {
    let c_like = |words: &'static str, quotes: &[Quote]| Rules {
        lang: Some(lang),
        words: words.split_whitespace().collect(),
        line: &["//"],
        block: Some(("/*", "*/")),
        quotes: quotes.to_vec(),
        ..Rules::default()
    };
    let hash = |words: &'static str, quotes: &[Quote]| Rules {
        line: &["#"],
        block: None,
        ..c_like(words, quotes)
    };
    match lang {
        Lang::C => c_like(C, &[DOUBLE, SINGLE]),
        Lang::Cs => c_like(
            CS,
            &[
                quote("\"\"\"", "\"\"\"", Escape::None, true),
                quote("$@\"", "\"", Escape::Twice, true),
                quote("@$\"", "\"", Escape::Twice, true),
                quote("@\"", "\"", Escape::Twice, true),
                DOUBLE,
                SINGLE,
            ],
        ),
        Lang::Java => c_like(JAVA, &[TRIPLE, DOUBLE, SINGLE]),
        Lang::Kotlin => Rules {
            nests: true,
            ..c_like(
                KOTLIN,
                &[
                    quote("\"\"\"", "\"\"\"", Escape::None, true),
                    DOUBLE,
                    SINGLE,
                ],
            )
        },
        Lang::Swift => Rules {
            nests: true,
            sigils: b"@#",
            ..c_like(SWIFT, &[TRIPLE, DOUBLE])
        },
        Lang::Go => c_like(GO, &[quote("`", "`", Escape::None, true), DOUBLE, SINGLE]),
        Lang::Rust => Rules {
            nests: true,
            ..c_like(RUST, &[quote("\"", "\"", BACK, true)])
        },
        Lang::Js | Lang::Ts => {
            let mut rules = c_like(JS, &[DOUBLE, SINGLE]);
            if lang == Lang::Ts {
                rules.words.extend(TS.split_whitespace());
            }
            rules.patterns = true;
            rules
        }
        Lang::Dart => Rules {
            nests: true,
            ..c_like(
                DART,
                &[
                    quote("r'''", "'''", Escape::None, true),
                    quote("r\"\"\"", "\"\"\"", Escape::None, true),
                    quote("r'", "'", Escape::None, false),
                    quote("r\"", "\"", Escape::None, false),
                    TRIPLE,
                    TRIPLE_SINGLE,
                    DOUBLE,
                    SINGLE,
                ],
            )
        },
        Lang::Php => Rules {
            line: &["//", "#"],
            any_case: true,
            sigils: b"$",
            ..c_like(
                PHP,
                &[quote("\"", "\"", BACK, true), quote("'", "'", BACK, true)],
            )
        },
        Lang::Python => Rules {
            sigils: b"@",
            ..hash(PYTHON, &[TRIPLE, TRIPLE_SINGLE, DOUBLE, SINGLE])
        },
        Lang::Ruby => Rules {
            patterns: true,
            sigils: b"@$",
            ..hash(
                RUBY,
                &[quote("\"", "\"", BACK, true), quote("'", "'", BACK, true)],
            )
        },
        Lang::Sh => Rules {
            sigils: b"$",
            ..hash(
                SH,
                &[
                    quote("$'", "'", BACK, true),
                    quote("\"", "\"", BACK, true),
                    quote("'", "'", Escape::None, true),
                ],
            )
        },
        Lang::PowerShell => Rules {
            any_case: true,
            block: Some(("<#", "#>")),
            sigils: b"$",
            ..hash(
                POWERSHELL,
                &[
                    quote("@\"", "\n\"@", Escape::None, true),
                    quote("@'", "\n'@", Escape::None, true),
                    quote("\"", "\"", Escape::By(b'`'), true),
                    quote("'", "'", Escape::Twice, true),
                ],
            )
        },
        Lang::R => hash(
            R,
            &[quote("\"", "\"", BACK, true), quote("'", "'", BACK, true)],
        ),
        Lang::Toml => Rules {
            key: Some(b'='),
            ..hash(
                "true false inf nan",
                &[
                    TRIPLE,
                    quote("'''", "'''", Escape::None, true),
                    DOUBLE,
                    quote("'", "'", Escape::None, false),
                ],
            )
        },
        Lang::Json => Rules {
            // Such as the settings of an editor have them.
            key: Some(b':'),
            ..c_like("true false null", &[DOUBLE])
        },
        Lang::Lua => Rules {
            line: &["--"],
            block: None,
            ..c_like(LUA, &[DOUBLE, SINGLE])
        },
        Lang::Sql => Rules {
            line: &["--"],
            any_case: true,
            ..c_like(
                SQL,
                &[
                    quote("'", "'", Escape::Twice, true),
                    quote("\"", "\"", Escape::Twice, true),
                    quote("`", "`", Escape::None, false),
                ],
            )
        },
        // Those have ways of their own.
        _ => Rules::default(),
    }
}

const C: &str = "alignas alignof asm auto bool break case catch char char16_t char32_t char8_t class co_await co_return \
    co_yield concept const const_cast consteval constexpr constinit continue decltype default delete do double \
    dynamic_cast else enum explicit export extern false final float for friend goto if inline int long mutable namespace \
    new noexcept nullptr operator override private protected public register reinterpret_cast requires restrict return \
    short signed sizeof static static_assert static_cast struct switch template this thread_local throw true try typedef \
    typeid typename union unsigned using virtual void volatile wchar_t while NULL";
const CS: &str = "abstract as async await base bool break byte case catch char checked class const continue decimal default \
    delegate do double else enum event explicit extern false finally fixed float for foreach get goto if implicit in init \
    int interface internal is lock long nameof namespace new null object operator out override params partial private \
    protected public readonly record ref required return sbyte sealed set short sizeof stackalloc static string struct \
    switch this throw true try typeof uint ulong unchecked unsafe ushort using value var virtual void volatile when where \
    while with yield";
const JAVA: &str = "abstract assert boolean break byte case catch char class const continue default do double else enum \
    extends false final finally float for goto if implements import instanceof int interface long native new non-sealed null \
    package permits private protected public record return sealed short static strictfp super switch synchronized this throw \
    throws transient true try var void volatile while yield";
const KOTLIN: &str = "abstract actual annotation as break by catch class companion const constructor continue crossinline data \
    do else enum expect external false final finally for fun get if import in infix init inline inner interface internal is \
    lateinit noinline null object open operator out override package private protected public reified return sealed set super \
    suspend tailrec this throw true try typealias val value var vararg when where while";
const SWIFT: &str = "actor any as associatedtype async await break case catch class continue convenience default defer deinit do \
    dynamic else enum extension fallthrough false fileprivate final for func get guard if import in indirect infix init inout \
    internal is isolated lazy let mutating nil nonisolated nonmutating open operator optional override postfix precedencegroup \
    prefix private protocol public repeat required rethrows return self Self set some static struct subscript super switch \
    throw throws true try typealias unowned var weak where while";
const GO: &str = "any bool break byte case chan comparable complex128 complex64 const continue default defer else error \
    fallthrough false float32 float64 for func go goto if import int int16 int32 int64 int8 interface iota map nil package \
    range return rune select string struct switch true type uint uint16 uint32 uint64 uint8 uintptr var";
const RUST: &str = "as async await bool break char const continue crate dyn else enum extern f32 f64 false fn for i128 i16 i32 \
    i64 i8 if impl in isize let loop match mod move mut pub ref return self Self static str struct super trait true type u128 \
    u16 u32 u64 u8 union unsafe use usize where while yield";
const JS: &str = "as async await break case catch class const continue debugger default delete do else export extends false \
    finally for from function get if import in instanceof let new null of return set static super switch this throw true try \
    typeof undefined var void while with yield";
const TS: &str = "abstract any asserts bigint boolean declare enum implements infer interface is keyof module namespace never \
    number object override private protected public readonly satisfies string symbol type unique unknown";
const DART: &str = "abstract as assert async await base bool break case catch class const continue covariant default deferred do \
    double dynamic else enum export extends extension external factory false final finally for Function get hide if implements \
    import in int interface is late library mixin new null num on operator part required rethrow return sealed set show static \
    String super switch sync this throw true try typedef var void when while with yield";
const PHP: &str = "abstract and array as bool break callable case catch class clone const continue declare default do echo else \
    elseif empty enddeclare endfor endforeach endif endswitch endwhile enum exit extends false final finally float fn for \
    foreach function global goto if implements include include_once instanceof insteadof int interface isset iterable list \
    match mixed namespace never new null object or print private protected public readonly require require_once return self \
    static string switch this throw trait true try unset use var void while xor yield";
const PYTHON: &str = "and as assert async await break case class continue def del elif else except False finally for from global \
    if import in is lambda match None nonlocal not or pass raise return self True try type while with yield";
const RUBY: &str = "alias and begin break case class def defined? do else elsif end ensure extend false for if in include module \
    next nil not or private protected public raise redo require require_relative rescue retry return self super then true \
    undef unless until when while yield";
const SH: &str = "alias break case continue declare do done echo elif else esac eval exec exit export fi for function if in local \
    printf read readonly return select set shift source test then time trap type typeset unset until while";
const POWERSHELL: &str = "begin break catch class continue data default do dynamicparam else elseif end enum exit filter finally \
    for foreach from function hidden if in param process return static switch throw trap try until using while -and -as \
    -band -bor -contains -eq -f -ge -gt -in -is -isnot -join -le -like -lt -match -ne -not -notcontains -notin -notlike \
    -notmatch -or -replace -split -xor";
const LUA: &str = "and break do else elseif end false for function goto if in local nil not or repeat return then true until while";
const R: &str = "break else FALSE for function if in Inf NA NaN next NULL repeat return TRUE while library require";
const SQL: &str = "add all alter and any as asc authorization autoincrement auto_increment avg begin between bigint binary blob \
    boolean by cascade case cast char character check coalesce collate column commit constraint count create cross current_date \
    current_time current_timestamp cursor database date datetime decimal declare default delete desc distinct double drop else \
    end escape except exec execute exists explain false fetch float for foreign from full function grant group having if ilike \
    in index inner insert int integer intersect interval into is join key left like limit max merge min natural not null \
    numeric nvarchar offset on or order outer over partition precision primary procedure real recursive references replace \
    returning returns revoke right rollback row rows select set smallint sum table temporary text then time timestamp to top \
    transaction trigger true truncate union unique update user using uuid values varchar view when where while with";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_begins_the_same_comes_after_what_is_longer() {
        for lang in [
            Lang::C,
            Lang::Cs,
            Lang::Java,
            Lang::Kotlin,
            Lang::Swift,
            Lang::Go,
            Lang::Rust,
            Lang::Python,
            Lang::Ruby,
            Lang::Php,
            Lang::Js,
            Lang::Ts,
            Lang::Json,
            Lang::Toml,
            Lang::Sql,
            Lang::Sh,
            Lang::PowerShell,
            Lang::Lua,
            Lang::R,
            Lang::Dart,
        ] {
            let rules = of(lang);
            assert!(!rules.words.is_empty() && !rules.quotes.is_empty());
            for (n, quote) in rules.quotes.iter().enumerate() {
                let mut before = rules.quotes[..n].iter();
                assert!(!before.any(|b| quote.open.starts_with(b.open)), "{quote:?}");
            }
            if rules.any_case {
                let mut words = rules.words.iter();
                assert!(words.all(|w| *w == w.to_lowercase()));
            }
        }
    }
}

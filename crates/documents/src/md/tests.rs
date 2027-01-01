use super::any::*;
use super::*;

#[test]
fn a_diff_is_the_longest_common_part() {
    let mut dice = Dice(7);
    for _ in 0..3000 {
        let (n, m, k) = (dice.roll(12), dice.roll(12), 1 + dice.roll(4));
        let a: Vec<_> = (0..n).map(|_| dice.roll(k)).collect();
        let b: Vec<_> = (0..m).map(|_| dice.roll(k)).collect();
        let mut table = vec![vec![0; m + 1]; n + 1];
        for i in 0..n {
            for j in 0..m {
                table[i + 1][j + 1] = if a[i] == b[j] {
                    table[i][j] + 1
                } else {
                    table[i][j + 1].max(table[i + 1][j])
                };
            }
        }
        let pairs = matches(&a, &b);
        assert_eq!(pairs.len(), table[n][m], "{a:?} {b:?}");
        assert!(pairs.iter().all(|&(i, j)| a[i] == b[j]));
        assert!(pairs.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
    }
}

fn changed(text: &str, change: impl FnOnce(&mut Vec<Block>)) -> String {
    let source = Source::new(text);
    let mut blocks = source.blocks.clone();
    change(&mut blocks);
    let written = write(&source, blocks).unwrap();
    assert_eq!(written.lost, Vec::<String>::new());
    written.text
}

fn runs(block: &mut Block) -> &mut Vec<Inline> {
    match &mut block.kind {
        Kind::Paragraph(runs) | Kind::Heading(_, runs) => runs,
        other => panic!("{other:?}"),
    }
}

fn say(block: &mut Block, text: &str) {
    *runs(block) = vec![Inline::text(text, Marks::default())];
}

fn items(block: &mut Block) -> &mut Vec<Item> {
    match &mut block.kind {
        Kind::List(list) => &mut list.items,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_change_leaves_the_rest_as_it_was_written() {
    let text = "Title\n=====\n\n*  a\n*  __b__\n\n\n+ x\n\n\n\nlast  \nline\n\n";
    let new = changed(text, |b| say(&mut b[0], "New"));
    assert_eq!(new, text.replace("Title", "New"));
    let new = changed(text, |b| say(&mut items(&mut b[1])[0].blocks[0], "c"));
    assert_eq!(new, text.replace("*  a", "*  c"));
    let new = changed(text, |b| drop(b.remove(1)));
    assert_eq!(new, "Title\n=====\n\n+ x\n\n\n\nlast  \nline\n\n");
    let new = changed(text, |b| b.push(paragraph("end")));
    assert_eq!(
        new,
        "Title\n=====\n\n*  a\n*  __b__\n\n\n+ x\n\n\n\nlast  \nline\n\nend\n\n"
    );
}

#[test]
fn a_list_keeps_its_numbers_and_its_depth() {
    let text = "1. a\n2. b\n   - x\n   - y\n3. c\n";
    let new = changed(text, |b| {
        let mut item = items(&mut b[0])[0].clone();
        say(&mut item.blocks[0], "new");
        items(&mut b[0]).insert(1, item);
    });
    assert_eq!(new, "1. a\n2. new\n3. b\n   - x\n   - y\n4. c\n");
    let new = changed(text, |b| {
        let inner = &mut items(&mut b[0])[1].blocks[1];
        say(&mut items(inner)[1].blocks[0], "z");
    });
    assert_eq!(new, text.replace('y', "z"));
    // Numbers that skip some are how the person wrote them.
    let odd = "1. a\n3. b\n5. c\n";
    let new = changed(odd, |b| say(&mut items(&mut b[0])[0].blocks[0], "x"));
    assert_eq!(new, odd.replace('a', "x"));
    let new = changed(odd, |b| {
        let item = items(&mut b[0])[2].clone();
        items(&mut b[0]).push(item);
    });
    assert_eq!(new, format!("{odd}6. c\n"));
    let high = "1. a\n999999999. b\n";
    let new = changed(high, |b| {
        let item = items(&mut b[0])[0].clone();
        items(&mut b[0]).push(item);
    });
    assert_eq!(new, format!("{high}999999999. a\n"));
    let ones = "1. a\n1. b\n";
    let new = changed(ones, |b| drop(items(&mut b[0]).remove(0)));
    assert_eq!(new, "1. b\n");
    let task = "- [ ] a **b**\n- [x] c\n- [ ]\n";
    let new = changed(task, |b| items(&mut b[0])[0].checked = Some(true));
    assert_eq!(new, task.replacen("[ ]", "[x]", 1));
}

#[test]
fn changed_and_removed_definitions_in_one_save() {
    let text = "[one][a] and [^note]\n\n[two][b]\n\n> [three][a]\n\n[a]: /old\n[b]: /keep\n\n[^note]: Details\n";
    let new = changed(text, |blocks| {
        let Kind::Raw(definitions) = &mut blocks[3].kind else {
            panic!()
        };
        *definitions = "[a]: /new".into();
    });
    // Only the reference that lost its definition needs to be written out on retry.
    assert_eq!(
        new,
        "[one][a] and [^note]\n\n[two](/keep)\n\n> [three][a]\n\n[a]: /new\n\n[^note]: Details\n"
    );
}

#[test]
fn changing_one_of_many_definitions_preserves_reference_spelling() {
    let mut text = String::new();
    let mut definitions = String::new();
    for i in 0..100 {
        text += &format!("See [section {i}][ID{i}].\n\n");
        definitions += &format!("[id{i}]: /item-{i}\n");
    }
    text += &definitions;
    let new = changed(&text, |blocks| {
        let Kind::Raw(definitions) = &mut blocks.last_mut().unwrap().kind else {
            panic!()
        };
        *definitions = definitions.replace("/item-50", "/new");
    });
    assert_eq!(new, text.replace("/item-50", "/new"));
}

#[test]
fn a_definition_many_use_can_go() {
    let mut text = String::from("[a]: http://x\n");
    for i in 0..30 {
        text += &format!("\n*{i}* [a]\n\n* * *\n");
    }
    let new = changed(&text, |b| drop(b.remove(0)));
    // The rules between them are as they were.
    let want = text[text.find('*').unwrap()..].replace("[a]", "[a](http://x)");
    assert_eq!(new, want);
}

#[test]
fn a_fence_and_marks_end_where_they_should() {
    let code = "~~~ ~lang\na\n~~~\n";
    let new = changed(code, |b| {
        let Kind::Code { text, .. } = &mut b[0].kind else {
            panic!()
        };
        *text = "b".into();
    });
    assert_eq!(new, "~~~ ~lang\nb\n~~~\n");
    let bold = Marks {
        bold: true,
        ..Marks::default()
    };
    let new = changed("x\n", |b| {
        *runs(&mut b[0]) = vec![Inline::text("C:\\a\\", bold)]
    });
    assert_eq!(new, "**C:\\a\\\\**\n");
    let link = Marks {
        link: Some(Link {
            href: "u".into(),
            title: String::new(),
        }),
        ..Marks::default()
    };
    let new = changed("x\n", |b| {
        *runs(&mut b[0]) = vec![Inline::text("C:\\", link)]
    });
    assert_eq!(new, "[C:\\\\](u)\n");
}

#[test]
fn a_table_changes_by_the_row() {
    let text = "| 名称 | n |\n|:-----|--:|\n| a | 1 |\n| b `x|y` | 2 |\n".replace("x|y", "x\\|y");
    let new = changed(&text, |b| {
        let Kind::Table(table) = &mut b[0].kind else {
            panic!()
        };
        table.rows[1].cells[1] = vec![Inline::text("3|4", Marks::default())];
    });
    assert_eq!(new, text.replace("| a | 1 |", "| a    | 3\\|4 |"));
}

#[test]
fn what_is_not_shown_is_source_and_stays() {
    for text in [
        "---\ntitle: a\n---\n\n# x\n",
        "---\ntitle: a\n---\n\n[a]: /url\r\n\r\n<div>\r\ntext\r\n</div>\r\n\r\nsee [a]\r\n",
        "a <kbd>b</kbd> $x_1 \\{ y$ c[^1]\n\n[^1]: note\n",
        "[a]: http://x \"t\"\n\nsee [a] and [this][a]\n",
        "> [!NOTE]\n> text\n",
        "<div>\n\n**x**\n\n</div>\n",
        "- a\n\n  <!-- b -->\n- c\n",
    ] {
        let source = Source::new(text);
        let raw = |b: &Block| matches!(&b.kind, Kind::Raw(_) | Kind::Quote(_) | Kind::List(_));
        let tags = format!("{:?}", source.blocks).contains("Raw(");
        assert!(
            tags && source.blocks.iter().any(raw),
            "{:#?}",
            source.blocks
        );
        assert_eq!(changed(text, |_| ()), text);
        // With words changed next to it.
        let new = changed(text, |b| b.push(paragraph("*")));
        assert!(new.starts_with(text.trim_end()), "{new}");
    }
    let text = "see [a] and [this][A]\n\n[a]: http://x\n";
    let new = changed(text, |b| {
        runs(&mut b[0]).push(Inline::text("!", Marks::default()))
    });
    assert_eq!(new, text.replace("[A]\n", "[A]!\n"));
}

#[test]
fn chinese_punctuation_in_bold() {
    let bold = Marks {
        bold: true,
        ..Marks::default()
    };
    let source = Source::new("");
    let write = |runs: Vec<Inline>| {
        let done = write(&source, vec![Block::new(Kind::Paragraph(runs))]).unwrap();
        (done.text, done.lost.len())
    };
    let plain = |t: &str| Inline::text(t, Marks::default());
    assert_eq!(
        write(vec![
            plain("他说"),
            Inline::text("“你好。”", bold.clone()),
            plain("然后")
        ]),
        ("他说“**你好。**”然后\n".into(), 0)
    );
    assert_eq!(
        write(vec![Inline::text("注意：", bold.clone()), plain("小心")]),
        ("**注意**：小心\n".into(), 0)
    );
    assert_eq!(
        write(vec![Inline::text("注意：", bold), plain(" 小心")]),
        ("**注意：** 小心\n".into(), 0)
    );
}

#[test]
fn as_little_is_escaped_as_can_be() {
    for (said, text) in [
        ("snake_case 3 * 4 [x] 50% ~5", "snake_case 3 * 4 [x] 50% ~5"),
        ("*a* b", "\\*a\\* b"),
        ("# a", "\\# a"),
        ("1. a", "1\\. a"),
        ("- a", "\\- a"),
        ("C:\\dir\\", "C:\\dir\\"),
        ("a\\*b", "a\\\\*b"),
        ("&amp; &", "\\&amp; &"),
        ("<b> 1 < 2", "\\<b> 1 < 2"),
        ("---", "\\---"),
    ] {
        assert_eq!(
            changed("", |b| b.push(paragraph(said))),
            format!("{text}\n")
        );
    }
}

/// All that is said, without marks and spaces.
fn said(blocks: &[Block]) -> String {
    let mut blocks = canon(blocks.to_vec());
    let mut out = String::new();
    let mut all = Vec::new();
    all_runs(&mut blocks, &mut all);
    for runs in all {
        for run in runs {
            out.push_str(&match &run.what {
                What::Text(t) | What::Raw(t) => t.clone(),
                What::Break => String::new(),
                What::Image { src, alt, .. } => format!("{src}{alt}"),
            });
        }
    }
    out.retain(|c| !c.is_whitespace());
    out
}

/// Files made of all kinds of parts, changed at random: what is written says what was on the screen.
#[test]
fn any_change_can_be_written() {
    let mut dice = Dice(std::env::var("FT_SEED").map_or(1, |s| s.parse().unwrap()));
    let rounds = std::env::var("FT_ROUNDS").map_or(4000, |s| s.parse().unwrap());
    let (mut refused, mut lost) = (0, 0);
    for _ in 0..rounds {
        let mut text = String::new();
        for _ in 0..dice.roll(7) {
            let mut part = PARTS[dice.roll(PARTS.len())].to_owned();
            match dice.roll(8) {
                0 => part = format!("> {}", part.replace('\n', "\n> ")),
                1 => part = format!("- {}", part.replace('\n', "\n  ")),
                2 => part = format!("7) {}", part.replace('\n', "\n   ")),
                _ => {}
            }
            text.push_str(&part);
            text.push_str(["\n\n", "\n\n", "\n\n", "\n", "\n\n\n"][dice.roll(5)]);
        }
        let source = Source::new(&text);
        let same =
            write(&source, source.blocks.clone()).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
        assert_eq!(same.text, text);
        let mut blocks = source.blocks.clone();
        for _ in 0..1 + dice.roll(3) {
            change(&mut blocks, &mut dice);
        }
        match write(&source, blocks.clone()) {
            Err(e) => {
                refused += 1;
                if std::env::var("FT_SHOW").is_ok() {
                    println!("---- {e:?}\n{text}\n>>>>\n{}", dump(&canon(blocks), 0));
                }
            }
            Ok(done) => {
                lost += done.lost.len();
                if !done.lost.is_empty() && std::env::var("FT_LOST").is_ok() {
                    println!("LOST {:?}\n{}", done.lost, dump(&canon(blocks.clone()), 0));
                }
                let again = Source::new(&done.text);
                assert_eq!(
                    said(&again.blocks),
                    said(&blocks),
                    "\n{text}\n>>>>\n{}",
                    done.text
                );
                let twice = write(&again, again.blocks.clone()).unwrap();
                assert_eq!(twice.text, done.text);
            }
        }
    }
    println!("{refused} refused, {lost} lost marks, of {rounds}");
    assert!(refused * 200 < rounds, "{refused} refused");
}

#[test]
#[ignore = "reads the files named in FT_MD"]
fn files_named() {
    for file in std::env::var("FT_MD").unwrap().split(';') {
        let text = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        let began = std::time::Instant::now();
        let source = Source::new(&text);
        let read = began.elapsed();
        let began = std::time::Instant::now();
        let same = write(&source, source.blocks.clone()).unwrap();
        println!(
            "{file}: {} blocks, read {read:?}, written {:?}",
            source.blocks.len(),
            began.elapsed()
        );
        assert!(same.text == text, "{file}");
        // Every block by itself, written without a look at the file.
        let empty = Source {
            blocks: Vec::new(),
            text: String::new(),
            ..Source::new(&text)
        };
        let mut bad = 0;
        for block in &source.blocks {
            if let Err(e) = write(&empty, vec![block.clone()]) {
                bad += 1;
                println!(
                    "  cannot write: {e:?}\n{}",
                    text[block.span.0.clone()]
                        .chars()
                        .take(300)
                        .collect::<String>()
                );
            }
        }
        let raw = source
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, Kind::Raw(_)))
            .count();
        println!("  {raw} raw, {bad} bad");
        for b in source
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, Kind::Raw(_)))
            .take(4)
        {
            println!(
                "  raw: {:?}",
                text[b.span.0.clone()].chars().take(70).collect::<String>()
            );
        }
    }
}

#[test]
#[ignore = "shows what the parser says of FT_TEXT"]
fn events() {
    let text = std::env::var("FT_TEXT").unwrap().replace("\\n", "\n");
    let options =
        pulldown_cmark::Options::all() - pulldown_cmark::Options::ENABLE_SMART_PUNCTUATION;
    for (event, range) in pulldown_cmark::Parser::new_ext(&text, options).into_offset_iter() {
        println!("{range:?} {event:?} {:?}", &text[range.clone()]);
    }
    println!("{}", dump(&Source::new(&text).blocks, 0));
}

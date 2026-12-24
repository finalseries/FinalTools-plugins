//! A person at a window that is not on the screen.

use std::fs;

use gpui::{ClipboardItem, TestAppContext, VisualTestContext};

use super::*;
use crate::store::Store;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let folder = format!("ft-editor-desk-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn open<'a>(
        &self,
        begin: Begin,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Desk>, &'a mut VisualTestContext) {
        cx.update(|cx| Shared::set(Store::new(&self.0.join("data")), cx));
        let (desk, cx) = cx.add_window_view(|window, cx| Desk::new(begin, window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (desk, cx)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> String {
    desk.update(cx, |d, cx| d.text(cx).unwrap().0)
}

fn paste(text: &str, cx: &mut VisualTestContext) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
    cx.simulate_keystrokes("ctrl-v");
}

#[gpui::test]
fn typing_and_saving_changes_only_that_place(cx: &mut TestAppContext) {
    let folder = Folder::new("type");
    let old = "标题\r\n===\r\n\r\n*  一项\r\n*  两项\r\n\r\n| a|b |\r\n|--|--|\r\n| 1|2 |\r\n";
    let path = folder.file("a.md", old);
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    desk.update(cx, |d, cx| {
        assert!(!d.dirty(cx) && matches!(d.page, Page::Rich { .. }))
    });
    cx.simulate_keystrokes("end");
    cx.simulate_input("好");
    desk.update(cx, |d, cx| assert!(d.dirty(cx)));
    cx.simulate_keystrokes("ctrl-s");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        old.replacen("标题", "标题好", 1)
    );
    desk.update(cx, |d, cx| {
        assert!(!d.dirty(cx) && d.status == "已保存");
        assert_eq!(
            fs::read_dir(cx.global::<Shared>().store.backups())
                .unwrap()
                .count(),
            1
        );
    });
    cx.simulate_keystrokes("ctrl-z");
    assert!(cx.update(|_, cx| desk.read(cx).dirty(cx)));
    cx.simulate_keystrokes("ctrl-s");
    assert_eq!(fs::read_to_string(&path).unwrap(), old);
}

#[gpui::test]
fn the_keys_of_the_document(cx: &mut TestAppContext) {
    let folder = Folder::new("keys");
    let (desk, cx) = folder.open(Begin::New(Kind::Markdown), cx);
    cx.simulate_input("one two");
    cx.simulate_keystrokes("ctrl-left shift-end ctrl-b end enter");
    assert_eq!(text(&desk, cx), "one **two**\n");
    cx.simulate_input("three four");
    cx.simulate_keystrokes("ctrl-backspace");
    assert_eq!(text(&desk, cx), "one **two**\n\nthree\n");
    cx.simulate_keystrokes("ctrl-home ctrl-delete");
    assert_eq!(text(&desk, cx), "**two**\n\nthree\n");
    cx.simulate_keystrokes("ctrl-end enter");
    cx.simulate_input("``` code");
    cx.simulate_keystrokes("ctrl-enter");
    cx.simulate_input("after");
    assert_eq!(
        text(&desk, cx),
        "**two**\n\nthree\n\n```\ncode\n```\n\nafter\n"
    );
}

#[gpui::test]
fn markdown_is_pasted_as_what_it_says(cx: &mut TestAppContext) {
    let folder = Folder::new("paste");
    let (desk, cx) = folder.open(Begin::New(Kind::Markdown), cx);
    let table = "# 题\r\n\r\n- 甲\r\n- **乙**\r\n\r\n| a | b |\r\n| --- | --- |\r\n| 1 | 2 |";
    paste(table, cx);
    let whole = format!("{}\n", table.replace("\r\n", "\n"));
    assert_eq!(text(&desk, cx), whole);
    // Copied here it is the same again, and others get the words.
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    let item = cx.read_from_clipboard().unwrap();
    assert!(
        !item.text().unwrap().contains(['*', '|', '#']),
        "{:?}",
        item.text()
    );
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(text(&desk, cx), "#\n", "the block the caret is left in");
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(text(&desk, cx), whole);
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    // In the middle of words.
    paste("和**粗**的", cx);
    cx.simulate_keystrokes("ctrl-home");
    paste("前", cx);
    assert!(
        text(&desk, cx).contains("和**粗**的"),
        "{}",
        text(&desk, cx)
    );
}

#[gpui::test]
fn closing_asks_and_another_programs_change_is_not_lost(cx: &mut TestAppContext) {
    let folder = Folder::new("close");
    let path = folder.file("a.txt", "one");
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    cx.simulate_input("x");
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    desk.update(cx, |d, _| assert!(d.question.is_none() && !d.closing));
    // The keys belong to the document again.
    cx.simulate_input("y");
    assert_eq!(text(&desk, cx), "xyone");
    fs::write(&path, "other").unwrap();
    cx.simulate_keystrokes("ctrl-s");
    assert_eq!(fs::read_to_string(&path).unwrap(), "other");
    desk.update_in(cx, |d, window, cx| {
        assert!(d
            .question
            .as_ref()
            .unwrap()
            .text
            .contains("刚被别的程序改过"));
        d.answer(Then::Over, window, cx);
    });
    assert_eq!(fs::read_to_string(&path).unwrap(), "xyone");
    // Changed and changed back is not a change.
    cx.simulate_input("z");
    cx.simulate_keystrokes("backspace");
    desk.update_in(cx, |d, window, cx| assert!(d.may_close(window, cx)));
    // Without changes here, a change there is read.
    fs::write(&path, "once more").unwrap();
    desk.update_in(cx, |d, window, cx| d.look(window, cx));
    assert_eq!(text(&desk, cx), "once more");
}

#[gpui::test]
fn what_was_not_saved_comes_back(cx: &mut TestAppContext) {
    let folder = Folder::new("draft");
    let path = folder.file("a.md", "- 一\n\n尾\n");
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    cx.simulate_input("新");
    let place = desk.update(cx, |d, cx| {
        d.keep(cx);
        d.place.clone()
    });
    // As the next program finds it.
    let left = place.with_file_name("0-0.json");
    fs::rename(&place, &left).unwrap();
    let (at, draft) = desk.update(cx, |_, cx| cx.global::<Shared>().store.left().remove(0));
    assert_eq!(at, left);
    desk.update_in(cx, |d, window, cx| {
        d.begin(Begin::Draft(at, draft), window, cx)
    });
    cx.run_until_parked();
    assert!(!left.exists() && place.exists(), "it is kept again, once");
    assert_eq!(text(&desk, cx), "- 新一\n\n尾\n");
    cx.simulate_keystrokes("ctrl-s");
    assert_eq!(fs::read_to_string(&path).unwrap(), "- 新一\n\n尾\n");
    assert!(!place.exists());
}

#[gpui::test]
fn source_and_back(cx: &mut TestAppContext) {
    let folder = Folder::new("turn");
    let path = folder.file("a.md", "# 一\n\n二\n\n* 三\n* 四\n");
    let (desk, cx) = folder.open(Begin::File(path), cx);
    cx.simulate_keystrokes("down ctrl-/");
    cx.simulate_input("**x** ");
    desk.update(cx, |d, _| assert!(matches!(d.page, Page::Plain(_))));
    assert_eq!(text(&desk, cx), "# 一\n\n**x** 二\n\n* 三\n* 四\n");
    cx.simulate_keystrokes("ctrl-/");
    cx.simulate_input("y");
    assert_eq!(text(&desk, cx), "# 一\n\n**yx** 二\n\n* 三\n* 四\n");
    desk.update(cx, |d, cx| assert!(d.dirty(cx)));
}

#[gpui::test]
fn finding_and_links(cx: &mut TestAppContext) {
    let folder = Folder::new("find");
    let path = folder.file(
        "a.md",
        "| 甲 | Word |\n| --- | --- |\n| 乙 | word |\n\nwords\n",
    );
    let (desk, cx) = folder.open(Begin::File(path), cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("word");
    cx.simulate_keystrokes("enter enter escape");
    cx.simulate_input("字");
    assert!(
        text(&desk, cx).contains("字 ") && !text(&desk, cx).contains(" word "),
        "{}",
        text(&desk, cx)
    );
    cx.simulate_keystrokes("ctrl-f");
    paste("words", cx);
    cx.simulate_keystrokes("enter escape ctrl-k");
    cx.simulate_input("https://a.b/");
    cx.simulate_keystrokes("enter");
    assert!(
        text(&desk, cx).ends_with("\n[words](https://a.b/)\n"),
        "{}",
        text(&desk, cx)
    );
    // Another address for all of it, from within; then none.
    cx.simulate_keystrokes("left right ctrl-k ctrl-a");
    cx.simulate_input("c.md");
    cx.simulate_keystrokes("enter");
    assert!(
        text(&desk, cx).ends_with("\n[words](c.md)\n"),
        "{}",
        text(&desk, cx)
    );
    cx.simulate_keystrokes("left right ctrl-k ctrl-a backspace enter");
    assert!(
        text(&desk, cx).ends_with("\nwords\n"),
        "{}",
        text(&desk, cx)
    );
}

#[gpui::test]
fn a_character_the_file_cannot_have(cx: &mut TestAppContext) {
    let folder = Folder::new("code");
    let path = folder.0.join("a.txt");
    fs::write(&path, encoding_rs::BIG5.encode("這是中文檔案的內容").0).unwrap();
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    assert_eq!(text(&desk, cx), "這是中文檔案的內容");
    cx.simulate_input("😀");
    cx.simulate_keystrokes("ctrl-s");
    desk.update(cx, |d, _| assert!(d.question.is_some()));
    cx.simulate_keystrokes("enter");
    assert_eq!(fs::read_to_string(&path).unwrap(), "😀這是中文檔案的內容");
}

#[gpui::test]
fn saved_elsewhere_the_old_file_stays(cx: &mut TestAppContext) {
    let folder = Folder::new("elsewhere");
    let path = folder.0.join("a.txt");
    let old = encoding_rs::BIG5.encode("這是中文檔案的內容").0;
    fs::write(&path, &old).unwrap();
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    cx.simulate_input("😀");
    // The question about the encoding goes on to the place that was chosen.
    let to = folder.0.join("b.txt");
    cx.simulate_keystrokes("ctrl-shift-s");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    assert_eq!(fs::read(&path).unwrap(), *old);
    assert_eq!(fs::read_to_string(&to).unwrap(), "😀這是中文檔案的內容");
    // One that came while the question was there.
    cx.simulate_input("😀");
    desk.update(cx, |d, _| d.file.form.code = Code::Old(encoding_rs::BIG5));
    let late = folder.0.join("d.txt");
    cx.simulate_keystrokes("ctrl-shift-s");
    cx.simulate_new_path_selection(|_| Some(late.clone()));
    cx.run_until_parked();
    fs::write(&late, "late").unwrap();
    cx.simulate_keystrokes("enter");
    assert_eq!(fs::read_to_string(&late).unwrap(), "late");
    desk.update(cx, |d, _| {
        assert!(d.question.as_ref().unwrap().text.contains("已经存在"))
    });
    // UTF-8 was agreed to and is not asked about again.
    desk.update_in(cx, |d, window, cx| {
        assert_eq!(d.file.form.code, Code::Old(encoding_rs::BIG5));
        d.answer(Then::Replace, window, cx);
        assert!(d.question.is_none() && d.file.form.code == Code::Utf8);
    });
    assert_eq!(fs::read_to_string(&late).unwrap(), "😀😀這是中文檔案的內容");
    cx.simulate_keystrokes("backspace");
    // The end of the name was added here, so the system did not ask about this one.
    let there = folder.file("c.txt", "theirs");
    cx.simulate_keystrokes("ctrl-shift-s");
    cx.simulate_new_path_selection(|_| Some(there.with_extension("")));
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(&there).unwrap(), "theirs");
    desk.update_in(cx, |d, window, cx| {
        assert!(d.question.as_ref().unwrap().text.contains("已经存在"));
        d.answer(Then::Replace, window, cx);
    });
    assert_eq!(fs::read_to_string(&there).unwrap(), "😀這是中文檔案的內容");
}

#[gpui::test]
fn source_stays_source(cx: &mut TestAppContext) {
    let folder = Folder::new("stays");
    // Long, and written by another program meanwhile.
    let long = "字\n\n".repeat(LONG / 4);
    let path = folder.file("a.md", &long);
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    fs::write(&path, format!("{long}x\n")).unwrap();
    desk.update_in(cx, |d, window, cx| {
        d.look(window, cx);
        assert!(matches!(d.page, Page::Plain(_)));
        assert!(d.text(cx).unwrap().0.ends_with("x\n"));
    });
    // A few bytes that are no text: only to be looked at.
    let bytes = ["\u{feff}# 标题\n".as_bytes(), &[0xFF]].concat();
    let path = folder.0.join("b.md");
    fs::write(&path, bytes).unwrap();
    desk.update_in(cx, |d, window, cx| assert!(d.load(&path, window, cx)));
    cx.simulate_keystrokes("ctrl-/");
    desk.update(cx, |d, _| {
        assert!(d.file.locked.is_some() && matches!(d.page, Page::Plain(_)))
    });
}

#[gpui::test]
fn a_new_file_gets_a_place(cx: &mut TestAppContext) {
    let folder = Folder::new("new");
    let (desk, cx) = folder.open(Begin::Start, cx);
    cx.simulate_keystrokes("ctrl-n");
    cx.simulate_input("a");
    cx.simulate_keystrokes("ctrl-s");
    let to = folder.0.join("名字");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(to.with_extension("md")).unwrap(), "a\n");
    desk.update(cx, |d, cx| {
        assert!(!d.dirty(cx));
        assert_eq!(cx.global::<Shared>().store.recent().len(), 1);
    });
}

fn words(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> String {
    desk.update(cx, |d, cx| match &d.page {
        Page::Word(view) => view.read(cx).editor.text().trim_end().to_owned(),
        _ => panic!("no Word document"),
    })
}

#[gpui::test]
fn a_word_file_from_new_to_saved_to_opened_again(cx: &mut TestAppContext) {
    let folder = Folder::new("word");
    let (desk, cx) = folder.open(Begin::New(Kind::Word), cx);
    desk.update(cx, |d, cx| assert!(!d.dirty(cx)));
    cx.simulate_input("标题一");
    cx.simulate_keystrokes("ctrl-alt-1 enter");
    cx.simulate_input("one two one");
    cx.simulate_keystrokes("shift-home ctrl-b end");
    assert_eq!(words(&desk, cx), "标题一\none two one");
    // All of them in one step.
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("one");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("1");
    cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(words(&desk, cx), "标题一\n1 two 1");
    desk.update(cx, |d, _| {
        assert!(d.status.contains("2 处"), "{}", d.status)
    });
    cx.simulate_keystrokes("escape ctrl-z");
    assert_eq!(words(&desk, cx), "标题一\none two one");
    // One after the other.
    cx.simulate_keystrokes("ctrl-home ctrl-h");
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter tab");
    cx.simulate_input("3");
    cx.simulate_keystrokes("enter");
    assert_eq!(words(&desk, cx), "标题一\n3 two one");
    cx.simulate_keystrokes("escape ctrl-s");
    let to = folder.0.join("报告");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    let path = to.with_extension("docx");
    desk.update_in(cx, |d, window, cx| {
        assert!(
            !d.dirty(cx) && d.path() == Some(&path),
            "{} {:?} {:?} {:?}",
            d.status,
            d.path(),
            d.clean,
            d.question.as_ref().map(|q| &q.text)
        );
        // A draft of it, as the next program finds it.
        d.word(cx, |e| e.insert("稿"));
        d.keep(cx);
        assert!(d.kept && d.place.with_extension("bin").exists());
        let place = d.place.with_file_name("0-0.json");
        fs::rename(&d.place, &place).unwrap();
        fs::rename(d.place.with_extension("bin"), place.with_extension("bin")).unwrap();
        let (at, draft) = cx.global::<Shared>().store.left().remove(0);
        d.begin(Begin::Draft(at, draft), window, cx);
        assert!(d.dirty(cx) && !place.exists() && !place.with_extension("bin").exists());
    });
    assert!(words(&desk, cx).contains('稿'));
    cx.simulate_keystrokes("ctrl-s");
    desk.update_in(cx, |d, window, cx| {
        assert!(!d.dirty(cx) && !d.place.exists(), "{}", d.status);
        assert!(d.load(&path, window, cx));
    });
    assert!(words(&desk, cx).contains('稿'));
}

#[gpui::test]
fn menus_open_and_close(cx: &mut TestAppContext) {
    let folder = Folder::new("menus");
    let (desk, cx) = folder.open(Begin::New(Kind::Word), cx);
    for menu in [
        menus::Menu::Style,
        menus::Menu::Font,
        menus::Menu::Table,
        menus::Menu::More(3),
    ] {
        desk.update(cx, |d, cx| {
            d.toggle(menu, 100.);
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        desk.update(cx, |d, _| assert!(d.menu.is_none()));
    }
    // The keys belong to the document.
    cx.simulate_input("x");
    assert_eq!(words(&desk, cx), "x");
    desk.update_in(cx, |d, window, cx| d.insert_table(2, 2, window, cx));
    cx.run_until_parked();
    cx.simulate_input("a");
    cx.simulate_keystrokes("tab tab tab tab");
    cx.simulate_input("b");
    desk.update(cx, |d, cx| {
        let Page::Word(view) = &d.page else { panic!() };
        assert!(view.read(cx).table_corner().is_some());
        assert_eq!(
            view.read(cx).sheet().cells.len(),
            6,
            "the last cell adds a row"
        );
    });
}

#[gpui::test]
fn replacing_in_markdown_and_text(cx: &mut TestAppContext) {
    let folder = Folder::new("replace");
    let path = folder.file("a.md", "**one** two\n\n- one\n");
    let (desk, cx) = folder.open(Begin::File(path), cx);
    for _ in 0..2 {
        cx.simulate_keystrokes("ctrl-h");
        cx.simulate_input("one");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("x");
        cx.simulate_keystrokes("ctrl-enter escape");
        assert_eq!(text(&desk, cx), "**x** two\n\n- x\n");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&desk, cx), "**one** two\n\n- one\n");
        cx.simulate_keystrokes("ctrl-/");
    }
}

fn pdf(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> Entity<PdfView> {
    desk.update(cx, |d, _| match &d.page {
        Page::Pdf(view) => view.clone(),
        _ => panic!("no PDF"),
    })
}

#[gpui::test]
fn a_pdf_is_marked_written_on_changed_and_saved(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, says, HELLO};
    use crate::pdf::Tool;
    use gpui::{Modifiers, MouseButton};
    cx.executor().allow_parking();
    let folder = Folder::new("pdf");
    let path = folder.0.join("a.pdf");
    fs::write(&path, sample(&[HELLO, HELLO], 0)).unwrap();
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    let view = pdf(&desk, cx);
    let place = |words: &str, cx: &mut VisualTestContext| {
        view.update(cx, |v, _| v.place_of(0, words))
            .expect("the words are there")
    };
    let click = |at: gpui::Point<gpui::Pixels>, cx: &mut VisualTestContext| {
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    };
    let count = |cx: &mut VisualTestContext| view.update(cx, |v, _| v.paper.notes(0).len());
    desk.update(cx, |d, cx| {
        assert!(!d.dirty(cx) && d.free(cx) && !d.replaces(cx))
    });

    // Text is chosen with the mouse and marked.
    let at = place("wide", cx);
    cx.simulate_mouse_down(
        at.origin + gpui::point(px(1.), px(3.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(at.center(), MouseButton::Left, Modifiers::default());
    let end = gpui::point(at.right() - px(1.), at.center().y);
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    assert_eq!(view.update(cx, |v, _| v.selected()), "wide");
    cx.simulate_keystrokes("h");
    assert_eq!(count(cx), 1);
    desk.update(cx, |d, cx| assert!(d.dirty(cx)));

    // A line of the page is changed.
    view.update(cx, |v, cx| v.set_tool(Tool::Retype, cx));
    let at = place("wide", cx).center();
    click(at, cx);
    cx.simulate_keystrokes("end");
    cx.simulate_input("s");
    cx.simulate_keystrokes("enter");
    assert!(!view.update(cx, |v, _| v.typing()));
    assert!(view
        .update(cx, |v, _| says(&v.paper, 0))
        .contains("Hello wide worlds"));

    // Words that would go past the edge do not go in, and are not lost.
    let at = place("wide", cx).center();
    click(at, cx);
    cx.simulate_keystrokes("end");
    let long = " and on".repeat(20);
    cx.simulate_input(&long);
    cx.simulate_keystrokes("ctrl-s");
    let asked = |cx: &mut VisualTestContext| desk.update(cx, |d, _| d.question.is_some());
    assert!(asked(cx) && !fs::read(&path).unwrap().is_empty());
    assert!(!view.update(cx, |v, _| says(&v.paper, 0)).contains("and on"));
    cx.simulate_keystrokes("escape");
    assert!(!asked(cx) && view.update(cx, |v, _| v.typing()));
    cx.simulate_keystrokes("enter");
    assert!(asked(cx), "the same words again");
    cx.simulate_keystrokes("escape escape");
    assert!(!asked(cx) && !view.update(cx, |v, _| v.typing()));
    desk.update(cx, |d, cx| assert!(d.dirty(cx)));

    // Words are written, and what is typed is saved without more ado.
    view.update(cx, |v, cx| v.set_tool(Tool::Write, cx));
    let below = place("third", cx).center() + gpui::point(px(0.), px(90.));
    click(below, cx);
    cx.simulate_input("批注 v");
    cx.simulate_keystrokes("ctrl-s");
    let now = Paper::open(fs::read(&path).unwrap()).unwrap();
    assert!(says(&now, 0).contains("Hello wide worlds") && now.notes(0).len() == 2);
    assert_eq!(now.notes(0)[1].look.as_ref().unwrap().text, "批注 v");
    desk.update(cx, |d, cx| assert!(!d.dirty(cx) && d.status == "已保存"));

    // All of it is taken back.
    for _ in 0..3 {
        cx.simulate_keystrokes("ctrl-z");
    }
    assert_eq!(count(cx), 0);
    assert!(view
        .update(cx, |v, _| says(&v.paper, 0))
        .contains("Hello wide world\n"));
    cx.simulate_keystrokes("ctrl-shift-z");
    assert_eq!(count(cx), 1);

    // What was not saved comes back.
    let place = desk.update(cx, |d, cx| {
        d.keep(cx);
        d.place.clone()
    });
    let left = place.with_file_name("0-0.json");
    fs::rename(&place, &left).unwrap();
    fs::rename(place.with_extension("bin"), left.with_extension("bin")).unwrap();
    let (at, draft) = desk.update(cx, |_, cx| cx.global::<Shared>().store.left().remove(0));
    desk.update_in(cx, |d, window, cx| {
        d.begin(Begin::Draft(at, draft), window, cx)
    });
    let view = pdf(&desk, cx);
    assert_eq!(view.update(cx, |v, _| v.paper.notes(0).len()), 1);
    desk.update(cx, |d, cx| assert!(d.dirty(cx)));

    // Finding goes through the pages.
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("wide");
    for _ in 0..100 {
        cx.simulate_keystrokes("enter");
        std::thread::sleep(Duration::from_millis(20));
        cx.run_until_parked();
        if desk
            .update(cx, |d, _| d.entry.as_ref().and_then(|e| e.nth))
            .is_some_and(|n| n.1 == 2)
        {
            return;
        }
    }
    panic!("not found");
}

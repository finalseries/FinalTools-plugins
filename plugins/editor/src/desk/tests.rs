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

/// The draft of a window as the next program finds it.
fn left(d: &mut Desk, cx: &mut Context<Desk>) -> (PathBuf, Draft) {
    d.keep(cx);
    assert!(d.kept);
    let store = &cx.global::<Shared>().store;
    let first = d.place.with_file_name("0-0.json");
    fs::rename(&d.place, &first).unwrap();
    let draft = store.left().remove(0).1;
    let at = d.place.with_file_name("0-1.json");
    assert!(store.keep(&at, &draft));
    Store::unkeep(&first);
    Store::unkeep(&d.place);
    store.left().remove(0)
}

fn paste(text: &str, cx: &mut VisualTestContext) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
    cx.simulate_keystrokes("ctrl-v");
}

#[gpui::test]
fn a_failed_periodic_draft_warns_and_a_retry_clears_the_warning(cx: &mut TestAppContext) {
    let folder = Folder::new("draft-blocked");
    let (desk, cx) = folder.open(Begin::New(Kind::Text), cx);
    let blocked = folder.file("blocked", "");
    desk.update(cx, |d, _| d.place = blocked.join("draft.json"));
    cx.simulate_input("new");
    cx.executor().advance_clock(DRAFT * 2);
    cx.run_until_parked();
    desk.update(cx, |d, cx| {
        assert!(d.alarm && d.status.contains("草稿文件夹") && !d.kept);
        assert!(d.dirty(cx));
        d.place = cx.global::<Shared>().store.place();
        assert!(d.keep_latest(cx));
        assert!(!d.alarm && d.kept && d.place.exists());
    });
}

#[gpui::test]
fn word_serialization_failure_leaves_the_last_good_draft(cx: &mut TestAppContext) {
    let folder = Folder::new("draft-invalid");
    let (desk, cx) = folder.open(Begin::New(Kind::Word), cx);
    cx.simulate_input("good");
    desk.update(cx, |d, cx| {
        assert!(d.keep_latest(cx));
        let before = fs::read(&d.place).unwrap();
        let Page::Word(view) = &d.page else { panic!() };
        // Word XML cannot represent U+FFFF. Reading back the serialized text fails verification.
        view.update(cx, |v, _| v.editor.insert("\u{ffff}"));
        assert!(d.whole(cx).is_err());
        assert!(!d.keep_latest(cx));
        assert!(d.alarm && d.status.contains("草稿") && d.kept && d.dirty(cx));
        assert_eq!(fs::read(&d.place).unwrap(), before);
        let json: serde_json::Value = serde_json::from_slice(&before).unwrap();
        let bytes = fs::read(d.place.with_file_name(json["file"].as_str().unwrap())).unwrap();
        assert_eq!(Editor::open(bytes.into()).unwrap().text(), "good\n");
    });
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
fn paragraph_spacing_follows_the_displayed_blocks(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;

    let folder = Folder::new("paragraph-spacing");
    let file = folder.file(
        "a.md",
        "one\n\ntwo\n\n- a\n  - b\n\n|h|\n|---|\n|x|\n\nlast\n",
    );
    let (desk, cx) = folder.open(Begin::File(file), cx);
    let view = desk.update(cx, |d, _| {
        let Page::Rich { view, .. } = &d.page else {
            panic!()
        };
        view.clone()
    });
    let heights = |cx: &mut VisualTestContext| {
        view.update_in(cx, |v, window, _| {
            let doc = v.editor().document().clone();
            doc.iter_blocks()
                .filter(|(_, block)| block.kind() == "paragraph")
                .map(|(pos, _)| v.child_bounds(pos, window).unwrap().size.height)
                .collect::<Vec<_>>()
        })
    };
    let before = heights(cx);
    let [top, second, item, nested, header, cell, last] = before[..] else {
        panic!()
    };
    assert_eq!(top, second);
    assert_eq!(top, last);
    assert_eq!(item, nested);
    assert_eq!(header, cell);
    assert!(top > item && item > cell);
    view.update_in(cx, |v, window, cx| {
        v.replace_and_mark_text_in_range(None, "字🙂", None, window, cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |v, window, cx| {
        assert!(v.is_composing());
        // The preview shifts the second paragraph by three UTF-16 units.
        assert_eq!(v.child_bounds(DocPos(8), window).unwrap().size.height, top);
        v.unmark_text(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(heights(cx), before);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(heights(cx), before);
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

#[cfg(debug_assertions)] // GPUI records button bounds only in debug builds.
#[gpui::test]
fn cancelling_discard_keeps_the_draft_shown_on_the_start_page(cx: &mut TestAppContext) {
    let folder = Folder::new("start-draft");
    let store = Store::new(&folder.0.join("data"));
    let at = store.place().with_file_name("0-0.json");
    let path = folder.file("a.txt", "original");
    let draft = Draft {
        path: Some(path.clone()),
        known: hash(b"original"),
        kind: Kind::Text,
        body: Body::Text("unsaved".into()),
        typing: Default::default(),
    };
    assert!(store.keep(&at, &draft));
    let (desk, cx) = folder.open(Begin::Start, cx);
    let shown = desk.update(cx, |d, _| Rc::downgrade(&d.drafts[0].1));
    let drop_button = cx.debug_bounds("drop-0").unwrap().center();
    cx.simulate_click(drop_button, Default::default());
    desk.update(cx, |d, _| assert!(d.question.is_some()));
    fs::write(&at, b"{").unwrap();
    fs::write(&path, "external").unwrap();
    cx.simulate_keystrokes("escape");
    desk.update(cx, |d, _| assert!(d.question.is_none()));
    assert!(
        shown.strong_count() >= 2,
        "the list and button share the draft"
    );

    let restore = cx.debug_bounds("restore-0").unwrap().center();
    cx.simulate_click(restore, Default::default());
    assert_eq!(text(&desk, cx), "unsaved");
    assert!(!at.exists());
    desk.update(cx, |d, _| assert!(d.kept && d.place.exists()));
    cx.simulate_keystrokes("ctrl-s");
    desk.update(cx, |d, _| assert!(d.question.is_some()));
    assert_eq!(fs::read_to_string(path).unwrap(), "external");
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

#[test]
fn markdown_search_uses_utf16_bounds_and_limits_saved_positions() {
    let config = rich::config().unwrap();
    let document = |text: &str| {
        let blocks = vec![Node::textblock("paragraph", text)];
        gpdoc_plugin::prelude::Editor::from_document(&config, blocks).unwrap()
    };
    let range = |anchor, head| Selection::Text {
        anchor: DocPos(anchor),
        head: DocPos(head),
    };
    let mut cache = None;
    let mut editor = document("😀a a a");
    editor.select(range(6, 5)).unwrap();
    assert_eq!(
        rich::find(&editor, 1.into(), "a", true, &mut cache),
        Some((range(7, 8), 3, 3))
    );
    assert!(cache.is_some());
    assert_eq!(
        rich::find(&editor, 1.into(), "a", false, &mut cache),
        Some((range(3, 4), 1, 3))
    );
    let other = document("b");
    assert_eq!(editor.revision(), other.revision());
    assert_eq!(rich::find(&other, 2.into(), "a", true, &mut cache), None);
    assert!(cache.is_some());
    let dense = document(&"a".repeat(20_000));
    let last = rich::find(&dense, 3.into(), "a", false, &mut cache);
    assert_eq!(last, Some((range(20_000, 20_001), 20_000, 20_000)));
    assert!(cache.is_none());
}

#[gpui::test]
fn finding_in_markdown_follows_the_selection_and_the_open_file(cx: &mut TestAppContext) {
    let folder = Folder::new("find-markdown");
    let path = folder.file("one.md", "😀cat **CAT** Cat dog");
    let (desk, cx) = folder.open(Begin::File(path), cx);
    let check = |cx: &mut VisualTestContext, nth, selected| {
        desk.update(cx, |d, cx| {
            assert_eq!(d.entry.as_ref().unwrap().nth, Some(nth));
            assert_eq!(d.chosen(cx), selected);
        });
    };
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("cat");
    cx.simulate_keystrokes("enter");
    check(cx, (1, 3), "cat");
    cx.simulate_keystrokes("shift-enter");
    check(cx, (3, 3), "Cat");
    cx.simulate_keystrokes("f3 f3");
    check(cx, (2, 3), "CAT");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("dog");
    cx.simulate_keystrokes("enter");
    check(cx, (1, 1), "dog");
    cx.simulate_keystrokes("escape");
    desk.update(cx, |d, _| assert!(d.entry.is_none()));
    cx.simulate_keystrokes("ctrl-f enter");
    let other = folder.file("two.md", "DOG dog");
    desk.update_in(cx, |d, window, cx| {
        assert!(d.load(&other, window, cx));
        assert!(d.entry.is_none());
        d.focus_page(window, cx);
    });
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("dog");
    cx.simulate_keystrokes("enter");
    check(cx, (1, 2), "DOG");
}

#[gpui::test]
fn finding_in_markdown_after_replace_undo_and_redo(cx: &mut TestAppContext) {
    let folder = Folder::new("find-after-replace");
    let path = folder.file("a.md", "one ONE one");
    let (desk, cx) = folder.open(Begin::File(path), cx);
    let count = |cx: &mut VisualTestContext| {
        desk.update(cx, |d, _| d.entry.as_ref().unwrap().nth.unwrap().1)
    };
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter tab");
    cx.simulate_input("😀");
    cx.simulate_keystrokes("enter");
    assert_eq!(count(cx), 2);
    desk.update_in(cx, |d, window, cx| {
        assert_eq!(d.chosen(cx), "ONE");
        d.focus_page(window, cx);
    });
    cx.simulate_keystrokes("ctrl-z f3");
    assert_eq!(count(cx), 3);
    cx.simulate_keystrokes("ctrl-shift-z f3");
    assert_eq!(count(cx), 2);
    cx.simulate_input("x");
    cx.simulate_keystrokes("f3");
    assert_eq!(count(cx), 1);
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
fn single_replacements_advance_once_and_emit_one_change(cx: &mut TestAppContext) {
    let folder = Folder::new("plain-replace-next");
    let source = format!("One one\n{}ONE", "\n".repeat(64));
    let (desk, cx) = folder.open(Begin::File(folder.file("log.txt", &source)), cx);
    let changes = std::rc::Rc::new(std::cell::Cell::new(0));
    let view = desk.update(cx, |d, cx| {
        let Page::Plain(view) = &d.page else { panic!() };
        let count = changes.clone();
        cx.subscribe(view, move |_, _, _: &Changed, _| count.set(count.get() + 1))
            .detach();
        view.clone()
    });
    let check = |cx: &mut VisualTestContext, n, nth, chosen| {
        assert_eq!(changes.get(), n);
        desk.update(cx, |d, cx| {
            assert_eq!(d.entry.as_ref().unwrap().nth, nth);
            assert_eq!(d.chosen(cx), chosen);
        });
    };
    cx.simulate_keystrokes("ctrl-h tab enter");
    check(cx, 0, None, "");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("ONE");
    cx.simulate_keystrokes("tab enter");
    check(cx, 0, Some((1, 3)), "One");
    view.update(cx, |v, _| v.locked = true);
    cx.simulate_keystrokes("enter");
    check(cx, 0, Some((1, 3)), "One");
    view.update(cx, |v, _| v.locked = false);
    cx.simulate_keystrokes("enter");
    check(cx, 1, Some((1, 2)), "one");
    cx.simulate_keystrokes("enter");
    check(cx, 2, Some((1, 1)), "ONE");
    cx.simulate_keystrokes("enter");
    check(cx, 3, Some((0, 0)), "");
    assert_eq!(text(&desk, cx), format!(" \n{}", "\n".repeat(64)));
}

#[gpui::test]
fn plain_find_counts_across_files_and_replacements(cx: &mut TestAppContext) {
    let folder = Folder::new("plain-find");
    let a = folder.file("a.txt", "One one ONE");
    let b = folder.file("b.txt", "One one");
    let (desk, cx) = folder.open(Begin::File(a), cx);
    let check = |cx: &mut VisualTestContext, nth, selected| {
        desk.update(cx, |d, cx| {
            assert_eq!(d.entry.as_ref().and_then(|e| e.nth), Some(nth));
            assert_eq!(d.chosen(cx), selected);
        });
    };
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("ONE");
    cx.simulate_keystrokes("enter f3");
    check(cx, (2, 3), "one");
    cx.simulate_keystrokes("shift-enter shift-f3");
    check(cx, (3, 3), "ONE");
    cx.simulate_keystrokes("escape");
    desk.update_in(cx, |d, w, cx| d.begin(Begin::File(b), w, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter tab");
    check(cx, (1, 2), "One");
    cx.simulate_input("two");
    cx.simulate_keystrokes("enter");
    check(cx, (1, 1), "one");
    cx.simulate_keystrokes("ctrl-enter f3");
    check(cx, (0, 0), "");
    assert_eq!(text(&desk, cx), "two two");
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
        let (at, draft) = left(d, cx);
        let Body::File(whole) = draft.body.clone() else {
            panic!("{draft:?}")
        };
        d.begin(Begin::Draft(at.clone(), draft), window, cx);
        assert!(d.dirty(cx) && !at.exists() && !whole.exists());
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
fn replace_all_in_one_markdown_paragraph(cx: &mut TestAppContext) {
    let folder = Folder::new("paragraph-replace");
    let old = "🙂舊e\u{301}👩‍💻舊舊。\n";
    let new = "🙂新🚀e\u{301}👩‍💻新🚀新🚀。\n";
    let path = folder.file("a.md", old);
    let (desk, cx) = folder.open(Begin::File(path), cx);
    let view = desk.update(cx, |d, _| match &d.page {
        Page::Rich { view, .. } => view.clone(),
        _ => panic!(),
    });
    for find_first in [false, true] {
        cx.simulate_keystrokes("ctrl-home ctrl-h");
        cx.simulate_input("舊");
        if find_first {
            cx.simulate_keystrokes("enter");
        }
        cx.simulate_keystrokes("tab");
        cx.simulate_input("新🚀");
        let (before, selection) = view.update(cx, |v, _| {
            let e = v.editor();
            (e.document().clone(), e.selection())
        });
        assert_eq!(selection.bounds(&before).is_empty(), !find_first);
        cx.simulate_keystrokes("ctrl-enter escape");
        assert_eq!(text(&desk, cx), new);
        let caret = Selection::caret(DocPos(6));
        view.update(cx, |v, _| {
            let e = v.editor();
            let map = e.map_since(&before).unwrap();
            assert_eq!(map.changes().count(), if find_first { 3 } else { 1 });
            assert_eq!(e.selection(), caret);
        });
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&desk, cx), old);
        assert_eq!(view.update(cx, |v, _| v.editor().selection()), selection);
        cx.simulate_keystrokes("ctrl-shift-z");
        assert_eq!(text(&desk, cx), new);
        assert_eq!(view.update(cx, |v, _| v.editor().selection()), caret);
        cx.simulate_keystrokes("ctrl-z");
    }
}

#[gpui::test]
fn failed_markdown_replacements_preserve_the_document_and_preedit(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;

    let folder = Folder::new("failed-replace");
    let path = folder.file("a.md", "x🙂x🙂x\n");
    let (desk, cx) = folder.open(Begin::File(path), cx);
    let view = desk.update(cx, |d, _| match &d.page {
        Page::Rich { view, .. } => view.clone(),
        _ => panic!(),
    });
    view.update_in(cx, |v, w, cx| {
        let before = v.editor().document().clone();
        let revision = v.editor().revision();
        // The middle hit starts inside a surrogate pair. Even the valid last edit must roll back.
        let invalid = [(1, 2), (3, 4), (7, 8)];
        assert_eq!(rich::replace(v, &invalid, "y", w, cx), 0);
        assert_eq!(v.editor().document(), &before);
        v.replace_and_mark_text_in_range(None, "字", None, w, cx);
        let hits = rich::all(v.editor(), "x");
        assert_eq!(rich::replace(v, &hits, "y", w, cx), 0);
        assert!(v.is_composing());
        assert_eq!(v.editor().revision(), revision);
        assert_eq!(v.editor().document(), &before);
        v.unmark_text(w, cx);
    });
    assert_eq!(text(&desk, cx), "字x🙂x🙂x\n");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&desk, cx), "x🙂x🙂x\n");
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
fn a_draft_has_what_is_still_typed_on_a_pdf(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, says, HELLO};
    use crate::pdf::Tool;
    cx.executor().allow_parking();
    let folder = Folder::new("typed");
    let path = folder.0.join("a.pdf");
    fs::write(&path, sample(&[HELLO], 0)).unwrap();
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    let view = pdf(&desk, cx);
    let click = |words: &str, down: f32, cx: &mut VisualTestContext| {
        let at = view.update(cx, |v, _| v.place_of(0, words)).unwrap();
        let at = at.center() + gpui::point(px(0.), px(down));
        cx.simulate_click(at, gpui::Modifiers::default());
        cx.run_until_parked();
    };
    // As long as it takes until one is written.
    let kept = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(DRAFT * 2);
        cx.run_until_parked();
        desk.update(cx, |d, _| d.place.exists())
    };
    // The next program finds it. Nothing of what was typed is in the document yet.
    let next = |cx: &mut VisualTestContext| {
        desk.update_in(cx, |d, window, cx| {
            let (at, draft) = left(d, cx);
            let Body::File(whole) = &draft.body else {
                panic!("{draft:?}")
            };
            let paper = Paper::open(fs::read(whole).unwrap()).unwrap();
            assert!(says(&paper, 0).starts_with("Hello wide world\n"));
            assert_eq!(paper.notes(0).len(), 0);
            d.begin(Begin::Draft(at, draft), window, cx);
        });
        cx.run_until_parked();
        let view = pdf(&desk, cx);
        assert!(view.update(cx, |v, _| v.typing()));
        view
    };
    let dirty = |cx: &mut VisualTestContext| desk.update(cx, |d, cx| d.dirty(cx));

    // New words, not finished.
    view.update(cx, |v, cx| v.set_tool(Tool::Write, cx));
    click("third", 60., cx);
    assert!(!dirty(cx) && !kept(cx));
    cx.simulate_input("写到一半");
    assert!(dirty(cx) && kept(cx));
    view.update(cx, |v, cx| v.cancel(cx));
    assert!(!dirty(cx) && !kept(cx), "nothing is left of it");
    view.update(cx, |v, cx| v.set_tool(Tool::Write, cx));
    click("third", 60., cx);
    // Also with a letter that cannot be written.
    cx.simulate_input("写到一半ש");
    assert!(kept(cx));
    let view = next(cx);
    cx.simulate_keystrokes("backspace");
    cx.simulate_input("了");
    view.update(cx, |v, cx| {
        v.settle(cx);
        assert_eq!(
            v.paper.notes(0)[0].look.as_ref().unwrap().text,
            "写到一半了"
        );
        v.back(false, cx);
    });

    // A line of the page, and one that does not go in, before and after the question about that.
    let long = " and on".repeat(20);
    for (more, asked) in [("s", false), (&*long, false), (&*long, true)] {
        let view = pdf(&desk, cx);
        view.update(cx, |v, cx| v.set_tool(Tool::Retype, cx));
        let at = view.update(cx, |v, _| v.place_of(0, "wide")).unwrap();
        cx.simulate_click(at.center(), gpui::Modifiers::default());
        cx.simulate_keystrokes("end");
        cx.simulate_input(more);
        if asked {
            // The pages stay until it is answered.
            view.update(cx, |v, cx| v.turn(1, cx));
            cx.run_until_parked();
            view.update(cx, |v, _| {
                assert!(v.refused() && v.paper.leaves()[0].size == (400., 300.))
            });
            desk.update(cx, |d, _| assert!(d.question.take().is_some()));
        }
        assert!(dirty(cx) && kept(cx));
        let view = next(cx);
        view.update(cx, |v, cx| v.settle(cx));
        cx.run_until_parked();
        view.update(cx, |v, cx| {
            assert_eq!(says(&v.paper, 0).contains("worlds"), more == "s");
            assert_eq!((v.refused(), v.paper.notes(0).len()), (more != "s", 0));
            v.back(false, cx);
            v.cancel(cx);
        });
        desk.update(cx, |d, _| d.question = None);
    }
}

#[gpui::test]
fn a_failed_pdf_save_or_close_keeps_the_words_editable(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, HELLO};
    use crate::pdf::Tool;
    cx.executor().allow_parking();
    let folder = Folder::new("pdf-save-error");
    let path = folder.0.join("a.pdf");
    let original = sample(&[HELLO], 0);
    fs::write(&path, &original).unwrap();
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    let view = pdf(&desk, cx);
    let at = view.update(cx, |v, cx| {
        v.set_tool(Tool::Write, cx);
        v.place_of(0, "third").unwrap().center() + gpui::point(px(0.), px(60.))
    });
    cx.simulate_click(at, gpui::Modifiers::default());
    cx.simulate_input("helloש");
    desk.update(cx, |d, cx| d.keep(cx));
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    desk.update(cx, |d, cx| {
        assert!(d.alarm && d.dirty(cx) && d.place.exists(), "{}", d.status);
        assert_eq!(view.read(cx).pending(cx)["text"], "helloש");
    });
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!desk.update_in(cx, |d, window, cx| d.may_close(window, cx)));
    view.update(cx, |v, cx| v.turn(1, cx));
    cx.simulate_click(
        at + gpui::point(px(220.), px(-60.)),
        gpui::Modifiers::default(),
    );
    cx.simulate_keystrokes("end backspace ctrl-s");
    let paper = Paper::open(fs::read(&path).unwrap()).unwrap();
    assert_eq!(paper.leaves()[0].size, (400., 300.));
    assert_eq!(paper.notes(0)[0].look.as_ref().unwrap().text, "hello");
    desk.update(cx, |d, cx| assert!(!d.dirty(cx) && !d.place.exists()));

    // The same error while changing the note just saved.
    view.update(cx, |v, cx| v.set_tool(Tool::Write, cx));
    cx.simulate_click(at, gpui::Modifiers::default());
    cx.simulate_keystrokes("end");
    cx.simulate_input("ש");
    assert!(!desk.update_in(cx, |d, window, cx| d.may_close(window, cx)));
    view.update(cx, |v, cx| {
        let pending = v.pending(cx);
        assert_eq!(pending["note"], 0);
        assert_eq!(pending["text"], "helloש");
        assert_eq!(v.paper.notes(0)[0].look.as_ref().unwrap().text, "hello");
    });
}

#[gpui::test]
fn a_failed_pdf_cover_returns_to_the_text(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, says, HELLO};
    use crate::pdf::Tool;
    cx.executor().allow_parking();
    let folder = Folder::new("pdf-cover-error");
    let path = folder.0.join("a.pdf");
    fs::write(&path, sample(&[HELLO], 0)).unwrap();
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    let view = pdf(&desk, cx);
    view.update(cx, |v, cx| v.set_tool(Tool::Retype, cx));
    let at = view.update(cx, |v, _| v.place_of(0, "wide").unwrap().center());
    cx.simulate_click(at, gpui::Modifiers::default());
    cx.simulate_keystrokes("end");
    cx.simulate_input("sש");
    cx.simulate_keystrokes("ctrl-s");
    assert!(desk.update(cx, |d, _| d.question.is_some()));
    cx.simulate_keystrokes("enter");
    desk.update(cx, |d, cx| {
        assert!(
            d.alarm && d.dirty(cx) && d.question.is_none(),
            "{}",
            d.status
        );
        assert!(view.read(cx).typing());
        assert_eq!(view.read(cx).pending(cx)["text"], "Hello wide worldsש");
    });
    cx.simulate_keystrokes("end backspace ctrl-s");
    let paper = Paper::open(fs::read(path).unwrap()).unwrap();
    assert!(says(&paper, 0).starts_with("Hello wide worlds\n"));
    assert!(paper.notes(0).is_empty());
}

#[gpui::test]
fn pages_come_where_they_were_asked_for(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, says};
    cx.executor().allow_parking();
    let folder = Folder::new("insert");
    let page = |n: &str| format!("BT /F1 12 Tf 50 200 Td (Page {n}) Tj ET");
    let made = |all: &[&str]| {
        let all: Vec<_> = all.iter().map(|n| page(n)).collect();
        sample(&all.iter().map(|p| &**p).collect::<Vec<_>>(), 0)
    };
    let path = folder.0.join("a.pdf");
    fs::write(&path, made(&["1", "2", "3"])).unwrap();
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    let view = pdf(&desk, cx);
    let other = made(&["9"]);
    view.update(cx, |v, cx| {
        let first = v.here_id();
        // The person goes on, and moves the page, while the other file is read.
        v.show(2, None);
        v.insert(first, &other, cx);
        assert!(says(&v.paper, 1).contains('9'), "after the first");
        v.show(0, None);
        v.remove_page(cx);
        v.insert(first, &other, cx);
        assert_eq!(v.paper.leaves().len(), 3, "it is not there any more");
    });

    // A picture that comes when the file was read again is for the one before.
    let file = folder.0.join("p.png");
    fs::write(&file, b"x").unwrap();
    desk.update_in(cx, |d, window, cx| {
        d.picture(&file, window, cx);
        assert!(d.load(&path, window, cx));
    });
    cx.run_until_parked();
    desk.update(cx, |d, _| assert_eq!(d.status, OTHER.s()));
}

#[gpui::test]
fn the_page_that_was_chosen_stays_so(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, says};
    use crate::pdf::Tool;
    cx.executor().allow_parking();
    let folder = Folder::new("here");
    let path = folder.0.join("a.pdf");
    let page = |n| format!("BT /F1 12 Tf 50 200 Td (Page {n}) Tj ET");
    let all: Vec<_> = (0..12).map(page).collect();
    let all: Vec<_> = all.iter().map(|p| &**p).collect();
    fs::write(&path, sample(&all, 0)).unwrap();
    let (desk, cx) = folder.open(Begin::File(path), cx);
    let view = pdf(&desk, cx);
    // Small enough to see all of them.
    view.update(cx, |v, cx| v.set_zoom(Some(0.1), cx));
    cx.run_until_parked();
    view.update(cx, |v, cx| {
        v.show(1, None);
        cx.notify();
    });
    cx.run_until_parked();
    view.update(cx, |v, cx| {
        assert_eq!(v.here(), 1);
        v.remove_page(cx);
        assert_eq!(says(&v.paper, 0) + &says(&v.paper, 1), "Page 0Page 2");
    });
    // The letters of all pages that are seen are kept.
    for _ in 0..100 {
        if view.update(cx, |v, _| v.known()) == 11 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }
    assert_eq!(view.update(cx, |v, _| v.known()), 11);

    // A picture stays in the hand when it is put beside the pages.
    let mut png = std::io::Cursor::new(Vec::new());
    let dots = image::RgbaImage::from_pixel(8, 4, image::Rgba([200, 0, 0, 255]));
    dots.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let file = folder.0.join("p.png");
    fs::write(&file, png.get_ref()).unwrap();
    desk.update_in(cx, |d, window, cx| d.picture(&file, window, cx));
    cx.run_until_parked();
    let first = view.update(cx, |v, _| v.place_of(0, "page")).unwrap();
    let room = view.update(cx, |v, _| v.room());
    let beside = gpui::point(room.left() + px(3.), first.center().y);
    cx.simulate_click(beside, gpui::Modifiers::default());
    view.update(cx, |v, _| {
        assert!(v.tool == Tool::Stick && v.paper.notes(0).is_empty())
    });
    cx.simulate_click(first.center(), gpui::Modifiers::default());
    view.update(cx, |v, _| {
        assert!(v.tool == Tool::Look && v.paper.notes(0).len() == 1)
    });
    // One that is none, and one that is too large, are told of.
    for (size, why) in [(9, NO_PICTURE.s()), (65 << 20, "图片有 65 MB，太大了")] {
        fs::File::create(&file).unwrap().set_len(size).unwrap();
        desk.update_in(cx, |d, window, cx| d.picture(&file, window, cx));
        cx.run_until_parked();
        desk.update(cx, |d, _| assert_eq!(d.status, why));
    }
}

#[gpui::test]
fn a_text_is_not_saved_as_what_it_is_not(cx: &mut TestAppContext) {
    let folder = Folder::new("odd");
    let (desk, cx) = folder.open(Begin::New(Kind::Markdown), cx);
    cx.simulate_input("x");
    for (name, end) in [
        ("a.docx", "a.docx.md"),
        ("b.pdf", "b.pdf.md"),
        ("c.txt", "c.txt"),
    ] {
        desk.update_in(cx, |d, window, cx| d.ask_place(false, window, cx));
        cx.simulate_new_path_selection(|_| Some(folder.0.join(name)));
        cx.run_until_parked();
        assert!(folder.0.join(end).exists(), "{end}");
        assert_eq!(folder.0.join(name).exists(), name == end);
    }
}

#[gpui::test]
fn the_words_of_a_document_that_came_anew_are_counted_anew(cx: &mut TestAppContext) {
    let folder = Folder::new("count");
    let path = folder.0.join("a.docx");
    let made = |text: &str| {
        let mut editor = Editor::open(word::pack::new().into()).unwrap();
        editor.insert(text);
        editor.write().unwrap()
    };
    fs::write(&path, made("一二三")).unwrap();
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    assert_eq!(desk.update(cx, |d, cx| d.facts(cx)), "3 字");
    fs::write(&path, made("一二三四五")).unwrap();
    desk.update_in(cx, |d, window, cx| d.load(&path, window, cx));
    assert_eq!(desk.update(cx, |d, cx| d.facts(cx)), "5 字");
}

#[gpui::test]
fn a_pdf_is_marked_written_on_changed_and_saved(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, says, HELLO};
    use crate::pdf::Tool;
    use gpui::{Modifiers, MouseButton};
    cx.executor().allow_parking();
    let folder = Folder::new("pdf");
    let path = folder.0.join("a.pdf");
    let original = sample(&[HELLO, HELLO], 0);
    fs::write(&path, &original).unwrap();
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
    assert!(asked(cx));
    assert_eq!(fs::read(&path).unwrap(), original);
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
    desk.update_in(cx, |d, window, cx| {
        let (at, draft) = left(d, cx);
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

/// Chooses a kind of file and a place for it.
fn export(desk: &Entity<Desk>, end: &str, to: &Path, cx: &mut VisualTestContext) -> String {
    let formats = crate::export::Format::from(desk.update(cx, |d, _| d.kind));
    let format = *formats.iter().find(|f| f.end() == end).unwrap();
    desk.update_in(cx, |d, window, cx| d.export(format, window, cx));
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(to.to_owned()));
    cx.run_until_parked();
    desk.update(cx, |d, _| d.status.to_string())
}

#[gpui::test]
fn the_document_becomes_another_file_and_stays_itself(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = Folder::new("export");
    let path = folder.file("a.md", "# 题\n\n**粗**\n");
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    cx.simulate_keystrokes("end");
    cx.simulate_input("目");
    for end in ["docx", "pdf", "html", "txt"] {
        let to = folder.0.join(format!("b.{end}"));
        assert_eq!(export(&desk, end, &to, cx), format!("已导出 b.{end}"));
        let bytes = fs::read(&to).unwrap();
        // What is not saved yet is in it.
        match end {
            "docx" => {
                let editor = Editor::open(bytes.into()).unwrap();
                assert_eq!(editor.text().trim_end(), "题目\n粗");
            }
            "pdf" => {
                let said = crate::pdf::tests::says(&Paper::open(bytes).unwrap(), 0);
                assert!(said.contains("题目"), "{said}");
            }
            "html" => assert!(String::from_utf8(bytes).unwrap().contains("<h1>题目</h1>")),
            _ => assert_eq!(String::from_utf8(bytes).unwrap(), "题目\r\n\r\n粗\r\n"),
        }
    }
    desk.update(cx, |d, cx| {
        assert!(d.dirty(cx) && d.path() == Some(&*path));
        assert_eq!(cx.global::<Shared>().store.recent().len(), 1);
    });
    assert_eq!(fs::read_to_string(&path).unwrap(), "# 题\n\n**粗**\n");
}

#[gpui::test]
fn an_export_takes_no_other_file(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = Folder::new("export-over");
    let path = folder.file("a.html", "字\n");
    let (desk, cx) = folder.open(Begin::File(path.clone()), cx);
    // Its own place.
    assert!(export(&desk, "html", &path, cx).contains("正在编辑"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "字\n");
    // One that is there under the name with the right end, which the person was not asked about.
    let other = folder.file("b.pdf", "old");
    assert!(export(&desk, "pdf", &folder.0.join("b"), cx).contains("已经存在"));
    assert_eq!(fs::read_to_string(&other).unwrap(), "old");
    // One the system did ask about. It is kept with the backups.
    assert_eq!(export(&desk, "pdf", &other, cx), "已导出 b.pdf");
    assert!(fs::read(&other).unwrap().starts_with(b"%PDF"));
    desk.update(cx, |_, cx| {
        let backups = cx.global::<Shared>().store.backups();
        let mut kept = fs::read_dir(backups).unwrap();
        assert_eq!(
            fs::read(kept.next().unwrap().unwrap().path()).unwrap(),
            b"old"
        );
    });
}

#[gpui::test]
fn words_of_a_pdf_and_a_word_file_come_out(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, HELLO};
    cx.executor().allow_parking();
    let folder = Folder::new("export-pdf");
    let path = folder.0.join("a.pdf");
    fs::write(&path, sample(&[HELLO], 0)).unwrap();
    let (desk, cx) = folder.open(Begin::File(path), cx);
    let to = folder.0.join("a.docx");
    let said = export(&desk, "docx", &to, cx);
    assert!(said.starts_with("已导出 a.docx。只有文字"), "{said}");
    desk.update_in(cx, |d, window, cx| {
        d.begin(Begin::File(to.clone()), window, cx)
    });
    cx.run_until_parked();
    assert!(!words(&desk, cx).is_empty());
    let to = folder.0.join("c.md");
    assert_eq!(export(&desk, "md", &to, cx), "已导出 c.md");
    let text = fs::read_to_string(&to).unwrap();
    assert_eq!(text.trim(), words(&desk, cx).replace('\n', "\n\n"));
}

/// No Chinese in what is said, with the words to find where it was.
#[track_caller]
fn english(all: &[&str]) {
    for said in all {
        assert!(!lang::has_chinese(said), "{said}");
    }
}

/// The buttons of a window and what is below them.
fn buttons(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> Vec<String> {
    desk.update(cx, |d, cx| {
        let mut all = d.rest(0, cx);
        all.extend(d.right(cx));
        let mut out = vec![d.facts(cx), d.status.to_string()];
        for tool in all {
            out.extend([tool.name.into(), tool.keys.into()]);
            match tool.face {
                tools::Face::Words(words, _) => out.push(words.into()),
                tools::Face::Both(_, words) => out.push(words.into()),
                _ => {}
            }
        }
        english(&out.iter().map(String::as_str).collect::<Vec<_>>());
        out
    })
}

#[gpui::test]
fn all_of_it_is_in_english_too(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, HELLO};
    use crate::pdf::Tool;
    cx.executor().allow_parking();
    lang::with(lang::Lang::En, || {
        let folder = Folder::new("english");
        let (desk, cx) = folder.open(Begin::New(Kind::Word), cx);
        for menu in [
            menus::Menu::Export,
            menus::Menu::Style,
            menus::Menu::Font,
            menus::Menu::Size,
            menus::Menu::Table,
            menus::Menu::More(0),
        ] {
            desk.update(cx, |d, cx| {
                d.toggle(menu, 100.);
                cx.notify();
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("escape");
        }
        // In another language there is room for others.
        desk.update_in(cx, |d, window, cx| {
            d.toggle(menus::Menu::More(3), 100.);
            d.reword(window, cx);
            assert!(d.menu.is_none());
        });
        cx.simulate_input("one");
        let said = buttons(&desk, cx);
        assert_eq!(said[0], "1 word");
        assert!(said.iter().any(|s| s == "Normal"));
        cx.simulate_input(" two");
        assert_eq!(buttons(&desk, cx)[0], "2 words");
        assert_eq!(tools::size_name(24), "12");
        assert_eq!(menus::font_name("宋体"), "SimSun");
        assert_eq!(menus::font_name("simsun"), "SimSun");

        // The question when it is closed.
        desk.update_in(cx, |d, window, cx| {
            assert!(!d.may_close(window, cx));
            let question = d.question.as_ref().unwrap();
            assert_eq!(
                question.text,
                "Do you want to save the changes to “Untitled”?"
            );
            let answers: Vec<_> = question.answers.iter().map(|a| a.0).collect();
            assert_eq!(answers, ["Save", "Don’t Save", "Cancel"]);
            // Regression: it stayed in the language it was asked in.
            lang::with(lang::Lang::Zh, || {
                d.reword(window, cx);
                let question = d.question.as_ref().unwrap();
                assert_eq!(question.text, "要保存对“未命名”的修改吗？");
                let answers: Vec<_> = question.answers.iter().map(|a| a.0).collect();
                assert_eq!(answers, ["保存", "不保存", "取消"]);
            });
            d.answer(Then::Nothing, window, cx);
            d.say_locked();
        });

        // A text of each kind, and what is found and put in the place of it.
        let text = folder.file("a.txt", "x x\n");
        desk.update_in(cx, |d, window, cx| {
            assert!(d.load(&text, window, cx));
            d.enter_replace(window, cx);
        });
        cx.run_until_parked();
        cx.simulate_input("x");
        cx.run_until_parked();
        desk.update_in(cx, |d, window, cx| {
            d.replace(true, window, cx);
            assert_eq!(d.status, "Replaced 2 matches. Undo it all with Ctrl+Z");
            d.leave(window, cx);
        });
        let marked = folder.file("a.md", "# x\n\n- y\n");
        desk.update_in(cx, |d, window, cx| {
            assert!(d.load(&marked, window, cx));
            d.focus_page(window, cx);
        });
        cx.run_until_parked();
        let said = buttons(&desk, cx);
        assert!(said.iter().any(|s| s == "Heading 1"), "{said:?}");

        // A PDF and its tools.
        let path = folder.0.join("a.pdf");
        fs::write(&path, sample(&[HELLO], 0)).unwrap();
        desk.update_in(cx, |d, window, cx| assert!(d.load(&path, window, cx)));
        cx.run_until_parked();
        assert_eq!(buttons(&desk, cx)[0], "Page 1 of 1");
        let view = pdf(&desk, cx);
        for tool in [Tool::Mark, Tool::Write, Tool::Retype] {
            view.update(cx, |v, cx| v.set_tool(tool, cx));
            cx.run_until_parked();
            assert!(!buttons(&desk, cx)[1].is_empty());
        }
        view.update(cx, |v, cx| v.remove_page(cx));
        cx.run_until_parked();
        desk.update(cx, |d, _| {
            assert_eq!(d.status, "This is the only page, so it can’t be deleted");
            lang::with(lang::Lang::Zh, || assert!(lang::has_chinese(&d.status)));
        });

        // What cannot be opened, and a draft that cannot be kept.
        let gone = folder.0.join("gone.txt");
        let broken = folder.file("broken.docx", "no");
        for path in [&gone, &folder.0, &broken] {
            desk.update_in(cx, |d, window, cx| {
                assert!(!d.load(path, window, cx));
                assert!(d.status.starts_with("Couldn’t open “"), "{}", d.status);
                english(&[&d.status]);
                // Regression: why something does not work stayed in the language it was said in.
                lang::with(lang::Lang::Zh, || {
                    assert!(d.status.starts_with("打不开“"), "{}", d.status);
                });
            });
        }
        let blocked = folder.file("blocked", "");
        desk.update_in(cx, |d, window, cx| {
            d.begin(Begin::New(Kind::Text), window, cx);
            d.place = blocked.join("draft.json");
        });
        cx.simulate_input("new");
        desk.update(cx, |d, cx| {
            assert!(!d.keep_latest(cx));
            english(&[&d.status]);
            d.place = cx.global::<Shared>().store.place();
        });
        // Said in one language, it is taken back in the other.
        lang::with(lang::Lang::Zh, || {
            desk.update_in(cx, |d, window, cx| {
                d.reword(window, cx);
                assert!(d.keep_latest(cx) && d.status.is_empty());
            });
        });
    });
}

/// Regression: nothing was, and no note moved, while the pages were shown beside it.
#[gpui::test]
fn what_the_highlighter_is_drawn_over_is_highlighted(cx: &mut TestAppContext) {
    use crate::pdf::tests::{sample, HELLO};
    use crate::pdf::Tool;
    cx.executor().allow_parking();
    let folder = Folder::new("pdf-marker");
    let path = folder.0.join("a.pdf");
    fs::write(&path, sample(&[HELLO], 0)).unwrap();
    let (desk, cx) = folder.open(Begin::File(path), cx);
    let view = pdf(&desk, cx);
    view.update(cx, |v, cx| {
        v.panel = true;
        v.set_tool(Tool::Mark, cx);
    });
    cx.run_until_parked();
    let word = view.update(cx, |v, _| v.place_of(0, "wide").unwrap());
    let none = gpui::Modifiers::default();
    let (left, middle) = (word.left(), word.center().y);
    let [from, to] = [left + px(1.), word.right() - px(1.)].map(|x| gpui::point(x, middle));
    let button = gpui::MouseButton::Left;
    cx.simulate_mouse_down(from, button, none);
    for by in 1..=8 {
        cx.simulate_mouse_move(from + (to - from) * (by as f32 / 8.), button, none);
    }
    cx.simulate_mouse_up(to, button, none);
    view.update(cx, |v, _| assert_eq!(v.paper.notes(0).len(), 1));
}

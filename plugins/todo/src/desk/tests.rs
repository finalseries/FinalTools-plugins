use std::sync::{Arc, Mutex};

use ft_plugin_guest::core::protocol::FromPlugin;
use ft_plugin_guest::core::ui::{Kind, ListRow, Node, Tree};
use ft_plugin_guest::{sent, Host};

use super::*;
use crate::tasks::tests::{at, Folder};

/// A computer whose clock the test sets.
#[derive(Clone)]
struct Pc(Arc<Mutex<(Now, u32)>>);

impl Desktop for Pc {
    fn now(&self) -> Now {
        self.0.lock().unwrap().0
    }

    fn number(&self) -> String {
        let mut own = self.0.lock().unwrap();
        own.1 += 1;
        format!("n{}", own.1)
    }
}

struct Person {
    desk: Desk,
    pc: Pc,
    tree: Option<Tree>,
    folder: Folder,
}

impl Person {
    /// At 10:00 on Tuesday 8 December 2026.
    fn new() -> Person {
        let folder = Folder::new();
        let pc = Pc(Arc::new(Mutex::new((at(10, 0), 0))));
        let desk = Desk::new(
            Store::new(&folder.0),
            Host::default().remote(),
            Box::new(pc.clone()),
        );
        Person {
            desk,
            pc,
            tree: None,
            folder,
        }
    }

    fn clock(&self, hour: u16, minute: u16) {
        self.pc.0.lock().unwrap().0 = at(hour, minute);
    }

    /// Hands it over, and looks at what came of it.
    fn tell(&mut self, message: ToPlugin) {
        self.desk.hear(message);
        for (message, bytes) in sent() {
            assert_eq!(message.check(bytes.len()), Ok(()), "{message:?}");
            if let FromPlugin::Ui { tree } = message {
                assert_eq!(tree.check(), Ok(()));
                self.tree = Some(tree);
            }
        }
    }

    fn open(&mut self, answer: Option<u32>) {
        self.tell(ToPlugin::Open {
            api: 2,
            record: None,
            app: None,
            account: None,
            answer,
        });
    }

    fn write(&mut self, text: &str) {
        self.tell(ToPlugin::Input { text: text.into() });
    }

    fn event(&mut self, event: Event) {
        self.tell(ToPlugin::Event { event });
    }

    fn act(&mut self, action: &str) {
        self.event(Event::Acted {
            id: "actions".into(),
            action: action.into(),
        });
    }

    fn press(&mut self, id: &str) {
        assert!(self.node(id).is_some(), "no {id}");
        self.event(Event::Clicked { id: id.into() });
    }

    fn add(&mut self, text: &str) {
        self.write(text);
        self.act(view::ADD);
        self.write("");
    }

    fn node(&self, id: &str) -> Option<&Node> {
        self.tree.as_ref()?.find(id)
    }

    fn rows(&self, list: &str) -> Vec<ListRow> {
        match self.node(list).map(|n| &n.kind) {
            Some(Kind::List { rows }) => rows.clone(),
            None => vec![],
            other => panic!("{other:?}"),
        }
    }

    /// The titles of a list and what is under them.
    fn list(&self, list: &str) -> Vec<(String, String)> {
        let rows = self.rows(list).into_iter();
        rows.map(|r| (r.title, r.subtitle)).collect()
    }

    fn reads(&self, id: &str) -> &str {
        match self.node(id).map(|n| &n.kind) {
            Some(Kind::Text { text, .. }) => text,
            other => panic!("{id}: {other:?}"),
        }
    }

    fn row(&mut self, list: &str, button: Option<&str>) {
        let row = self.rows(list)[0].clone();
        let (list, id) = (list.to_owned(), row.id);
        self.event(match button {
            None => Event::RowClicked { list, row: id },
            Some(button) => {
                assert!(row.buttons.iter().any(|b| b.id == button), "no {button}");
                let button = button.into();
                Event::RowButton {
                    list,
                    row: id,
                    button,
                }
            }
        });
    }

    /// What another run would find.
    fn kept(&self) -> Book {
        Store::new(&self.folder.0).load().unwrap().0
    }
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

#[test]
fn what_is_typed_is_understood_before_it_is_put_down() {
    let mut p = Person::new();
    p.open(None);
    assert_eq!(p.reads("none"), "没有要做的事");
    p.write("明天下午3点 给小王回电话");
    assert_eq!(p.list("draft"), [pair("给小王回电话", "明天 15:00 提醒")]);
    assert!(p.kept().tasks.is_empty());
    p.act(view::ADD);
    assert_eq!(p.reads("did"), "已记下「给小王回电话」 · 明天 15:00 提醒");
    assert_eq!(p.list("later"), [pair("给小王回电话", "明天 15:00")]);
    assert_eq!(p.kept().tasks.len(), 1);
    // The text is still in the box: another Enter puts nothing down.
    let text = "明天下午3点 给小王回电话".to_owned();
    p.event(Event::Entered { text: text.clone() });
    p.write(&text);
    assert_eq!(p.kept().tasks.len(), 1);
    // And one more letter is another one.
    p.write("明天下午3点 给小王回电话2");
    assert_eq!(p.list("there").len(), 0);
    p.act(view::ADD);
    assert_eq!(p.kept().tasks.len(), 2);
    p.press(view::UNDO);
    // It is as if it was not put down yet.
    assert_eq!(p.list("draft").len(), 1);
    p.write("");
    assert_eq!(p.list("later").len(), 1);
    assert!(p.kept().tasks[1].gone);
    // What is typed finds what is there.
    p.write("小王");
    assert_eq!(p.list("there"), [pair("给小王回电话", "明天 15:00")]);
}

#[test]
fn it_is_put_down_from_finaltools_list_with_one_enter() {
    let mut p = Person::new();
    let text = "后天 体检";
    let a = p.desk.answer(7, text, AskFrom::Keyword).unwrap();
    assert_eq!(
        (&*a.title, &*a.text, &*a.enter, a.offer),
        ("体检", "后天", "记下", false)
    );
    p.open(Some(7));
    assert_eq!(p.tree, None, "nothing is drawn before its text");
    p.write(text);
    assert_eq!(p.list("later"), [pair("体检", "后天")]);
    // Enter told after it changes nothing.
    p.event(Event::Entered { text: text.into() });
    assert_eq!(p.kept().tasks.len(), 1);
    p.tell(ToPlugin::Close);

    // What was copied is an offer.
    let a = p.desk.answer(8, "周五交报告", AskFrom::Attached).unwrap();
    assert_eq!(
        (&*a.title, &*a.text, a.offer),
        ("加到待办", "交报告 · 周五", true)
    );
    // Opened otherwise, nothing is put down by itself.
    p.open(None);
    p.write("周五交报告");
    assert_eq!(p.kept().tasks.len(), 1);
    p.tell(ToPlugin::Close);
    p.desk.answer(9, "周五交报告", AskFrom::Attached).unwrap();
    p.open(Some(8));
    p.write("周五交报告");
    assert_eq!(p.kept().tasks.len(), 1, "another question's number");
    p.tell(ToPlugin::Close);

    assert_eq!(p.desk.answer(10, "  ", AskFrom::Keyword), None);
    assert_eq!(p.desk.answer(11, "love", AskFrom::Typed), None);
    p.desk.set(view::OFFER, &Value::On(false)).unwrap();
    assert_eq!(p.desk.answer(12, "周五交报告", AskFrom::Attached), None);
}

#[test]
fn a_press_finishes_it_and_can_be_taken_back() {
    let mut p = Person::new();
    p.open(None);
    p.add("今天18:00 做饭");
    p.row("today", None);
    assert_eq!(p.reads("did"), "已完成「做饭」");
    assert_eq!(p.list("today"), []);
    assert!(p.kept().tasks[0].done.is_some());
    p.press(view::UNDO);
    assert_eq!(p.list("today"), [pair("做饭", "18:00")]);
    assert_eq!(p.kept().tasks[0].done, None);
    // From the list of those that are done it comes back as well, and is not told of when its time went by.
    p.row("today", None);
    p.press(view::ALL_DONE);
    assert_eq!(p.list("done"), [pair("做饭", "今天 18:00")]);
    p.clock(19, 0);
    p.row("done", None);
    p.press(view::BACK);
    assert_eq!(p.list("today"), [pair("做饭", "18:00 · 时间已过")]);
    assert!(p.desk.cards().0.cards.is_empty());
    // Deleted, and back.
    p.row("today", Some(view::DELETE));
    assert!(p.kept().tasks[0].gone);
    p.press(view::UNDO);
    assert_eq!(p.kept().tasks[0].title, "做饭");
}

#[test]
fn its_title_and_its_time_are_changed() {
    let mut p = Person::new();
    p.open(None);
    p.add("今天18:00 做饭");
    p.row("today", Some(view::EDIT));
    let field = |p: &Person, id: &str| match &p.node(id).unwrap().kind {
        Kind::TextField { value, .. } => value.clone(),
        other => panic!("{other:?}"),
    };
    let save = |p: &Person| {
        let (_, actions) = p.tree.as_ref().unwrap().actions().unwrap();
        actions[0].enabled
    };
    let set = |p: &mut Person, id: &str, value: &str| {
        p.event(Event::Changed {
            id: id.into(),
            value: value.into(),
        });
    };
    assert_eq!(
        (field(&p, "title"), field(&p, "when")),
        pair("做饭", "今天 18:00")
    );
    for (when, means) in [
        ("明天 7点", Some("明天 07:00 提醒")),
        ("", Some("没有日期")),
        ("不知道", None),
        ("明天或后天", None),
        ("明天 随便", None),
        ("每天 7:00", None),
    ] {
        set(&mut p, "when", when);
        assert_eq!(save(&p), means.is_some(), "{when}");
        if let Some(means) = means {
            assert_eq!(p.reads("means"), means);
        }
    }
    // What is not understood is not saved.
    p.event(Event::Submitted {
        id: "when".into(),
        value: "不知道".into(),
    });
    assert!(p.node("when").is_some());
    // The buttons keep the time that is there.
    set(&mut p, "when", "今天 18:30");
    p.press("day.monday");
    assert_eq!(field(&p, "when"), "周一 18:30");
    set(&mut p, "title", " ");
    assert!(!save(&p));
    set(&mut p, "title", "做 晚饭");
    p.act(view::SAVE);
    assert_eq!(p.reads("did"), "已改成「做 晚饭」 · 周一 18:30 提醒");
    assert_eq!(p.list("later"), [pair("做 晚饭", "周一 18:30")]);
    p.press(view::UNDO);
    assert_eq!(p.list("today"), [pair("做饭", "18:00")]);
}

#[test]
fn one_of_a_day_before_keeps_its_time_until_it_is_changed() {
    let mut p = Person::new();
    p.open(None);
    p.add("今天18:00 做饭");
    let tomorrow = Now {
        wall: at(9, 0).wall.plus(24 * 60),
        ..at(9, 0)
    };
    p.pc.0.lock().unwrap().0 = tomorrow;
    // The panel stayed open over midnight.
    p.desk.tick();
    p.write("");
    assert_eq!(p.list("late"), [pair("做饭", "昨天 18:00")]);
    p.row("late", Some(view::EDIT));
    p.event(Event::Changed {
        id: "title".into(),
        value: "做晚饭".into(),
    });
    p.act(view::SAVE);
    assert_eq!(p.list("late"), [pair("做晚饭", "昨天 18:00")]);
    p.row("late", Some(view::TODAY));
    assert_eq!(p.list("today"), [pair("做晚饭", "18:00")]);
}

#[test]
fn a_button_for_the_day_keeps_a_time_that_is_gone_by_today() {
    for (minute, until, says) in [
        (10 * 60, None, "今天 10:00"),
        (12 * 60, None, "今天 12:00"),
        (10 * 60, Some(11 * 60), "今天 10:00–11:00"),
    ] {
        let mut p = Person::new();
        p.open(None);
        p.add("做饭");
        let now = at(15, 0);
        p.clock(15, 0);
        let due = Due {
            day: Some(now.wall.day.plus(-1)),
            minute: Some(minute),
            until,
        };
        let id = p.rows("some")[0].id.clone();
        p.desk.book.set_due(&id, due, now);
        p.write("");
        p.row("late", Some(view::EDIT));
        p.press("day.today");
        assert!(p.reads("means").starts_with(says), "{}", p.reads("means"));
        p.act(view::SAVE);
        let today = Due {
            day: Some(now.wall.day),
            ..due
        };
        assert_eq!(p.kept().tasks[0].due, today);
        p.row("today", Some(view::EDIT));
        p.press("day.none");
        p.act(view::SAVE);
        assert_eq!(p.kept().tasks[0].due, Due::default());
    }
}

#[test]
fn a_card_comes_up_when_it_is_due_and_the_buttons_do_what_they_say() {
    let mut p = Person::new();
    p.open(None);
    p.add("今天10:30 开会");
    p.add("今天10:30 倒水");
    let titles = |p: &Person| {
        let cards = p.desk.cards().0.cards;
        cards.into_iter().map(|c| c.title).collect::<Vec<_>>()
    };
    assert_eq!((titles(&p), p.desk.cards().1), (vec![], Some(30)));
    p.clock(10, 30);
    let (scene, next) = p.desk.cards();
    assert_eq!((scene.cards.len(), next), (2, None));
    let card = scene.cards[0].clone();
    assert_eq!((&*card.due, &*card.tomorrow), ("今天 10:30", "明天 10:30"));
    p.desk.act(Act::Later(card.of.clone()));
    assert_eq!(
        (titles(&p), p.desk.cards().1),
        (vec!["倒水".into()], Some(10))
    );
    p.write("");
    assert_eq!(p.list("today")[0].1, "10:30 · 10:40 再提醒");
    p.clock(10, 40);
    // It is the newer one now.
    assert_eq!(titles(&p), ["倒水", "开会"]);
    // The card that was there before is not about this.
    p.desk.act(Act::Tomorrow(card.of.clone()));
    assert_eq!(titles(&p), ["倒水", "开会"]);
    let again = p.desk.cards().0.cards[1].of.clone();
    p.desk.act(Act::Tomorrow(again));
    assert_eq!(titles(&p), ["倒水"]);
    p.write("");
    assert_eq!(p.list("later"), [pair("开会", "明天 10:30")]);
    p.desk.act(Act::Close(p.desk.cards().0.cards[0].of.clone()));
    assert_eq!(titles(&p), Vec::<String>::new());
    // Seen is not done.
    p.write("");
    assert_eq!(p.list("today").len(), 1);
    // One that is not there any more.
    let before = p.desk.changes;
    p.desk.act(Act::Done(Of {
        id: "other".into(),
        at: at(10, 30).wall,
    }));
    assert_eq!(p.desk.changes, before);
}

#[test]
fn those_missed_are_told_of_at_the_next_start_and_all_can_be_closed() {
    let mut p = Person::new();
    for n in 0..7 {
        p.open(None);
        p.add(&format!("今天11:0{n} 第{n}件"));
    }
    p.clock(20, 0);
    let desk = Desk::new(
        Store::new(&p.folder.0),
        Host::default().remote(),
        Box::new(p.pc.clone()),
    );
    p.desk = desk;
    let (scene, _) = p.desk.cards();
    assert_eq!((scene.cards.len(), scene.more), (4, 3));
    // One more came to be due after those the button was pressed for.
    p.open(None);
    p.add("今天20:01 洗碗");
    p.clock(20, 1);
    p.desk.act(Act::CloseAll(scene.last.unwrap()));
    assert_eq!(p.desk.cards().0.cards[0].title, "洗碗");
    p.desk.act(Act::CloseAll(at(20, 1).wall));
    assert_eq!(p.desk.cards().0.cards.len(), 0);
    assert!(p.kept().tasks.iter().all(|t| t.told && t.is_open()));
}

#[test]
fn nothing_is_written_over_what_is_not_understood() {
    let folder = Folder::new();
    let file = folder.0.join("todo.json");
    std::fs::write(&file, "{\"version\":9}").unwrap();
    let mut p = Person::new();
    p.desk = Desk::new(
        Store::new(&folder.0),
        Host::default().remote(),
        Box::new(p.pc.clone()),
    );
    assert_eq!(p.desk.answer(1, "买菜", AskFrom::Keyword), None);
    p.open(None);
    p.add("买菜");
    assert!(p.reads("trouble").contains("更新"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"version\":9}");
    assert!(p.desk.set(view::SOUND, &Value::On(false)).is_err());
}

#[test]
fn the_settings_say_what_is_so_and_do_what_is_set() {
    let mut p = Person::new();
    p.open(None);
    p.add("今天18:00 做饭");
    p.add("买菜");
    p.row("today", None);
    let page = p.desk.settings();
    page.check(0).unwrap();
    assert!(page.takes(view::CLEAR, &Value::Pressed));
    p.desk.set(view::CLEAR, &Value::Pressed).unwrap();
    assert!(p.kept().tasks[0].gone && !p.kept().tasks[1].gone);
    p.desk.settings().check(0).unwrap();
    for id in [view::REMIND, view::SOUND, view::OFFER] {
        p.desk.set(id, &Value::On(false)).unwrap();
    }
    let s = p.kept().settings;
    assert!(!s.remind && !s.sound && !s.offer);
}

#[test]
fn what_was_seen_is_what_is_put_down() {
    let mut p = Person::new();
    let text = "半小时后 开会";
    let a = p.desk.answer(1, text, AskFrom::Keyword).unwrap();
    assert_eq!(a.text, "今天 10:30 提醒");
    p.clock(10, 5);
    p.open(Some(1));
    p.write(text);
    assert_eq!(p.list("today"), [pair("开会", "10:30")]);
    p.write("");
    p.write("半小时后 喝水");
    assert_eq!(p.list("draft")[0].1, "今天 10:35 提醒");
    p.clock(10, 20);
    p.act(view::ADD);
    assert_eq!(p.list("today")[1], pair("喝水", "10:35"));
    // And so is what is written where it is changed.
    p.write("");
    p.row("today", Some(view::EDIT));
    p.event(Event::Changed {
        id: "when".into(),
        value: "半小时后".into(),
    });
    assert_eq!(p.reads("means"), "今天 10:50 提醒");
    p.clock(10, 25);
    p.act(view::SAVE);
    assert!(p.list("today").contains(&pair("开会", "10:50")));
}

#[test]
fn an_open_panel_says_when_a_time_is_over() {
    let mut p = Person::new();
    p.open(None);
    p.write("10:01 开会");
    assert_eq!(p.list("draft")[0].1, "今天 10:01 提醒");
    p.desk.tick();
    assert!(sent().is_empty(), "nothing is another");
    p.clock(10, 1);
    p.desk.tick();
    assert!(!sent().is_empty());
    p.event(Event::Clicked { id: "none".into() });
    assert_eq!(p.list("draft")[0].1, "今天 10:01，时间已过，不会提醒");
    p.tell(ToPlugin::Close);
    p.clock(10, 2);
    p.desk.tick();
    assert!(sent().is_empty());
}

#[test]
fn a_reminder_is_promised_only_where_there_is_one() {
    let mut p = Person::new();
    p.open(None);
    p.write("明天 15:00 开会");
    assert_eq!(p.list("draft")[0].1, "明天 15:00 提醒");
    p.desk.set(view::REMIND, &Value::On(false)).unwrap();
    p.write("明天 15:00 开会");
    assert_eq!(p.list("draft")[0].1, "明天 15:00，提醒已关闭");
    p.act(view::ADD);
    assert!(p.reads("did").ends_with("明天 15:00，提醒已关闭"));
    p.desk.set(view::REMIND, &Value::On(true)).unwrap();
    p.write("今天上午9点 开会");
    assert_eq!(p.list("draft")[0].1, "今天 09:00，时间已过，不会提醒");
}

#[test]
fn a_card_and_the_panel_do_not_undo_each_other() {
    let edited = |p: &mut Person| {
        p.open(None);
        p.add("今天10:30 开会");
        p.clock(10, 30);
        p.write("");
        p.row("today", Some(view::EDIT));
        p.event(Event::Changed {
            id: "title".into(),
            value: "开大会".into(),
        });
        p.desk.cards().0.cards[0].of.clone()
    };
    // Put off by its card while the title is changed: both are kept.
    let mut p = Person::new();
    let id = edited(&mut p);
    p.desk.act(Act::Tomorrow(id.clone()));
    p.act(view::SAVE);
    assert_eq!(p.list("later"), [pair("开大会", "明天 10:30")]);
    assert!(!p.kept().tasks[0].told);
    // That card was still to be seen for a moment: it says nothing of the new day.
    p.desk.act(Act::Close(id.clone()));
    p.desk.act(Act::Done(id));
    let task = p.kept().tasks[0].clone();
    assert!(!task.told && task.is_open());
    // Nor once that one has come.
    let id = task.id.clone();
    p.pc.0.lock().unwrap().0.wall = at(10, 30).wall.plus(24 * 60);
    let old = Of {
        id,
        at: at(10, 30).wall,
    };
    p.desk.act(Act::Close(old));
    assert_eq!(p.desk.cards().0.cards.len(), 1);
    // A day that was chosen here is the last word.
    let mut p = Person::new();
    let id = edited(&mut p);
    p.press("day.monday");
    p.desk.act(Act::Tomorrow(id));
    p.act(view::SAVE);
    assert_eq!(p.list("later"), [pair("开大会", "周一 10:30")]);
    // Done by its card: what was written is not lost, and can be saved without that being undone.
    let mut p = Person::new();
    let id = edited(&mut p);
    p.desk.act(Act::Done(id));
    p.event(Event::Changed {
        id: "title".into(),
        value: "开完大会".into(),
    });
    assert!(p.node("is-done").is_some());
    assert_eq!(p.reads("means"), "今天 10:30");
    p.act(view::SAVE);
    let task = p.kept().tasks[0].clone();
    assert_eq!((&*task.title, task.is_open()), ("开完大会", false));
    // With nothing written there is nothing to change any more.
    let mut p = Person::new();
    let id = edited(&mut p);
    p.event(Event::Changed {
        id: "title".into(),
        value: "开会".into(),
    });
    p.desk.act(Act::Done(id));
    assert_eq!(p.desk.page, Page::List);
    // Nor is what the card did taken back with what was done before.
    let mut p = Person::new();
    let id = edited(&mut p);
    p.act(view::SAVE);
    assert_eq!(p.reads("did"), "已改成「开大会」 · 今天 10:30");
    p.desk.act(Act::Done(id));
    p.write("");
    assert!(p.node(view::UNDO).is_none());
    assert!(p.kept().tasks[0].done.is_some());
}

#[test]
fn a_card_whose_work_is_not_kept_says_so() {
    let mut p = Person::new();
    p.open(None);
    p.add("今天10:30 开会");
    p.tell(ToPlugin::Close);
    p.clock(10, 30);
    // Nothing can be written where a folder stands in the way.
    std::fs::create_dir(p.folder.0.join("todo.json.new")).unwrap();
    let id = p.desk.cards().0.cards[0].of.clone();
    sent();
    p.desk.act(Act::Done(id));
    let says = |m: &FromPlugin| match m {
        FromPlugin::Notify { text, .. } => Some(text.clone()),
        _ => None,
    };
    let said: Vec<_> = sent().iter().filter_map(|(m, _)| says(m)).collect();
    assert_eq!(said, [view::UNSAVED]);
}

#[test]
fn a_long_list_is_shown_part_by_part() {
    let mut p = Person::new();
    let now = at(10, 0);
    for n in 0..450 {
        let draft = Draft::read(&format!("买菜 第{n}回"), now.wall, false).unwrap();
        p.desk.book.add(format!("n{n}"), &draft, now);
    }
    p.open(None);
    let shown = |p: &Person| ["some", "some.1", "some.2"].map(|id| p.rows(id).len());
    assert_eq!(shown(&p), [200, 0, 0]);
    p.press("more.some");
    assert_eq!(shown(&p), [200, 200, 0]);
    p.press("more.some");
    assert_eq!(shown(&p), [200, 200, 50]);
    assert!(p.node("more.some").is_none());
    p.row("some.2", None);
    assert_eq!(p.desk.book.done().len(), 1);
    // Each by itself.
    for task in p
        .desk
        .book
        .tasks
        .iter_mut()
        .filter(|t| t.is_open())
        .take(210)
    {
        task.due = Due::on(now.wall.day);
    }
    p.open(None);
    p.press("more.today");
    assert_eq!((p.rows("today.1").len(), p.rows("some.1").len()), (10, 0));
    // And so are those that are found.
    p.open(None);
    p.write("买菜");
    assert_eq!(p.rows("there").len(), 200);
    p.press("more.there");
    assert_eq!(p.rows("there.1").len(), 200);
    // Those that are done come back from any part of theirs.
    for task in &mut p.desk.book.tasks {
        task.done = Some(1);
    }
    p.open(None);
    p.press(view::ALL_DONE);
    p.press("more.done");
    p.row("done.1", None);
    assert_eq!(p.desk.book.done().len(), 449);
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("todo") else {
        return;
    };
    let mut p = Person::new();
    p.open(None);
    for text in [
        "今天11:30 给客户回电话",
        "今天15:00 项目周会",
        "今天 买牛奶和鸡蛋",
        "明天 9:30 送车去保养",
        "周五交季度报告",
        "下周三 19:00 和小李吃饭",
        "整理书架",
    ] {
        p.add(text);
    }
    let mut shoot = |p: &mut Person, name: &str, typed: &str| {
        // What was just done is not part of the picture.
        p.tell(ToPlugin::Close);
        p.open(None);
        p.write(typed);
        let tree = p.tree.clone().unwrap();
        let circles =
            view::PICTURES.map(|(id, b)| (FromPlugin::Picture { picture: id }, b.to_vec()));
        shots.take(circles);
        shots.take([(FromPlugin::Ui { tree }, vec![])]);
        shots.save(name, typed);
    };
    shoot(&mut p, "today", "");
    shoot(&mut p, "typed", "明天下午3点 给小王回电话");
    p.write("");
    p.row("today", Some(view::EDIT));
    let tree = p.tree.clone().unwrap();
    shots.take([(FromPlugin::Ui { tree }, vec![])]);
    shots.save("edit", "");
}

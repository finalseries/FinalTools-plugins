use super::super::tests::{details, entry, id, outside, snapshot};
use super::*;
use crate::metrics::identity::Sequence;
use crate::source::{Lack, Shown};

const PID: How = How {
    view: View::List,
    sort: Field::Pid,
    falling: false,
};

fn how(view: View) -> How {
    How { view, ..PID }
}

fn table(view: View, all: Vec<Entry>) -> Table {
    let mut table = Table::new(how(view));
    table.take(Some(snapshot(all)), false, Instant::now());
    // The keys of a test come at once, and are meant for what is there.
    table.before = None;
    table
}

/// `>` for each level, the name or number, and `+` or `-` for what can be opened.
fn drawn(table: &Table) -> Vec<String> {
    let row = |row: &Row| {
        let name = match &row.of {
            Of::Process(of) => of.id().pid.to_string(),
            Of::Group(of) => format!("{}x{}", of.name().shown(), of.members.len()),
        };
        let open = match row.is_open {
            None => "",
            Some(true) => "-",
            Some(false) => "+",
        };
        let ended = if row.has_ended { "!" } else { "" };
        format!("{}{name}{open}{ended}", ">".repeat(row.level))
    };
    table.rows.iter().map(row).collect()
}

fn key(pid: u32) -> Key {
    Key::Process(id(pid))
}

fn chosen(table: &Table) -> Option<u32> {
    match table.chosen()? {
        Key::Process(id) => Some(id.pid),
        Key::Group(_) => Some(0),
    }
}

fn group_of(table: &Table) -> Key {
    let is_group = |r: &&Row| matches!(r.key, Key::Group(_));
    table.rows.iter().find(is_group).unwrap().key.clone()
}

/// 1 has started 2 and 5, and 2 has started 3; 4 is by itself.
fn family() -> Vec<Entry> {
    vec![
        entry(1, "top.exe", 0),
        entry(2, "a.exe", 1),
        entry(3, "a.exe", 2),
        entry(4, "b.exe", 0),
        entry(5, "a.exe", 1),
    ]
}

/// Another process with the same number, name and path.
fn again(pid: u32, name: &str, parent: u32) -> Entry {
    let mut of = entry(pid, name, parent);
    of.of.id.created = Some(50_000 + u64::from(pid));
    of.of.id.sequence = Sequence::Known(50_000 + u64::from(pid));
    of
}

#[test]
fn the_three_views_have_the_same_processes() {
    let now = Instant::now();
    let mut table = table(View::Groups, family());
    assert_eq!(drawn(&table), ["1", "a.exex3+", "4"]);
    table.open_all(true, now);
    assert_eq!(drawn(&table), ["1", "a.exex3-", ">2", ">3", ">5", "4"]);
    table.set_how(how(View::List), now);
    assert_eq!(drawn(&table), ["1", "2", "3", "4", "5"]);
    table.set_how(how(View::Tree), now);
    assert_eq!(drawn(&table), ["1-", ">2-", ">>3", ">5", "4"]);
    table.open_all(false, now);
    assert_eq!(drawn(&table), ["1+", "4"]);
    assert_eq!(table.count(), (0, 5));
}

#[test]
fn whose_path_is_not_known_is_alone_and_the_same_name_elsewhere_is_another_group() {
    let mut all: Vec<_> = (1..=6).map(|n| entry(n, "a.exe", 0)).collect();
    for of in &mut all[2..4] {
        details(of, |d| d.program = Some(b"C:\\OTHER".map(u16::from).into()));
    }
    for of in &mut all[4..] {
        details(of, |d| {
            (d.path, d.program) = (Shown::Unavailable(Lack::Denied), None);
        });
    }
    let table = table(View::Groups, all);
    assert_eq!(drawn(&table), ["a.exex2+", "a.exex2+", "5", "6"]);
}

#[test]
fn what_is_chosen_is_the_process_and_not_its_place_or_its_number() {
    let now = Instant::now();
    let mut table = table(View::Tree, family());
    assert!(table.press(&key(2)));
    table.open(&key(2), false, now);
    assert_eq!(drawn(&table), ["1-", ">2+", ">5", "4"]);
    for falling in [true, false] {
        let sorted = How {
            falling,
            ..how(View::Tree)
        };
        table.set_how(sorted, now);
        assert_eq!(
            (chosen(&table), table.at()),
            (Some(2), if falling { 3 } else { 1 })
        );
    }
    for view in [View::List, View::Groups, View::Tree] {
        table.set_how(how(view), now);
        assert_eq!(chosen(&table), Some(2), "{view:?}");
        assert_eq!(table.rows()[table.at()].key, key(2), "it is to be seen");
    }
    // Its number goes to one that is the same in all that is shown.
    let mut all = family();
    all[1] = again(2, "a.exe", 1);
    all[2] = again(3, "a.exe", 2);
    assert_eq!(
        table.take(Some(snapshot(all)), false, now),
        Some(Lost::Ended)
    );
    assert_eq!(chosen(&table), None);
    let Key::Process(at) = table.rows()[1].key else {
        panic!()
    };
    assert_ne!(at, id(2));
    assert_eq!(
        drawn(&table)[..3],
        ["1-", ">2-", ">>3"],
        "open as any other is"
    );
}

#[test]
fn whoever_is_gone_leaves_the_keyboard_where_it_was() {
    let now = Instant::now();
    let mut table = table(View::List, family());
    table.press(&key(3));
    let left = |without: u32| {
        let mut all = family();
        all.retain(|e| e.id().pid != without);
        Some(snapshot(all))
    };
    assert_eq!(table.take(left(3), false, now), Some(Lost::Ended));
    assert_eq!((table.at(), chosen(&table)), (2, None));
    assert_eq!(table.rows()[2].key, key(4));
    // One above it goes: it stays with its process.
    table.take(left(9), false, now);
    table.press(&key(4));
    assert_eq!(table.take(left(1), false, now), None);
    assert_eq!((table.at(), chosen(&table)), (2, Some(4)));
}

#[test]
fn rows_stay_where_they_are_while_somebody_is_at_them() {
    let now = Instant::now();
    let mut table = table(View::Groups, family());
    table.open_all(true, now);
    table.press(&key(3));
    let mut all = family();
    all[3].private = Shown::Value(77);
    all.remove(2);
    all.push(entry(9, "new.exe", 0));
    let next = snapshot(all);
    assert_eq!(table.take(Some(next.clone()), true, now), Some(Lost::Ended));
    assert_eq!(drawn(&table), ["1", "a.exex2-", ">2", ">3!", ">5", "4"]);
    let Of::Process(of) = &table.rows()[5].of else {
        panic!()
    };
    assert_eq!(of.private, Shown::Value(77), "the numbers go on");
    assert!(!table.press(&key(3)), "it has ended");
    assert_eq!((table.at(), chosen(&table)), (3, None));
    // A new order is there at once.
    let falling = How {
        falling: true,
        ..table.how()
    };
    table.set_how(falling, now);
    assert_eq!(drawn(&table), ["9", "a.exex2-", ">5", ">2", "4", "1"]);
    table.set_how(how(View::Groups), now);
    table.take(Some(next), false, now);
    assert_eq!(drawn(&table), ["1", "a.exex2-", ">2", ">5", "4", "9"]);
}

#[test]
fn a_group_is_chosen_only_as_long_as_it_is_one() {
    let now = Instant::now();
    let mut table = table(View::Groups, family());
    let group = group_of(&table);
    assert!(table.press(&group));
    assert_eq!(table.set_how(how(View::List), now), Some(Lost::Ungrouped));
    table.set_how(how(View::Groups), now);
    assert_eq!(chosen(&table), None, "it does not come back");
    for is_still in [true, false] {
        table.take(Some(snapshot(family())), false, now);
        assert!(table.press(&group));
        let all = snapshot(family().into_iter().take(2).collect());
        let lost = table.take(Some(all), is_still, now);
        assert_eq!((lost, chosen(&table)), (Some(Lost::Ungrouped), None));
        assert!(!table.press(&group));
    }
}

#[test]
fn a_child_whose_parent_ends_comes_to_the_top_as_it_was() {
    let now = Instant::now();
    let mut all = family();
    all.push(entry(6, "c.exe", 3));
    let mut table = table(View::Tree, all.clone());
    table.open(&key(3), false, now);
    table.press(&key(3));
    all[1] = again(2, "a.exe", 1);
    assert_eq!(table.take(Some(snapshot(all)), false, now), None);
    assert_eq!(drawn(&table), ["1-", ">2", ">5", "3+", "4"]);
    assert_eq!(chosen(&table), Some(3));
}

#[test]
fn hundreds_of_levels_and_a_circle_are_drawn() {
    let mut all: Vec<_> = (1..=200).map(|n| entry(n, "deep.exe", n - 1)).collect();
    all.push(entry(300, "loop.exe", 0));
    let table = table(View::Tree, all);
    assert_eq!(table.rows().len(), 201);
    assert_eq!(table.rows()[199].level, 199);
}

#[test]
fn a_search_opens_what_it_needs_and_leaves_no_trace() {
    let now = Instant::now();
    let mut table = table(View::Tree, family());
    let look = |text| Query::new(text, false);
    table.open(&key(2), false, now);
    let before = drawn(&table);
    table.press(&key(4));
    assert_eq!(table.look_for(look("3"), now), Some(Lost::Unseen));
    assert_eq!(drawn(&table), ["1-", ">2-", ">>3"]);
    let seen: Vec<_> = table.rows().iter().map(|r| r.seen).collect();
    assert_eq!(seen, [Seen::Above, Seen::Above, Seen::Found(Hit::Own)]);
    assert_eq!(table.count(), (1, 5));
    // One above it can be chosen, and is lost in a view where it is not shown.
    assert!(table.press(&key(1)));
    table.open(&key(1), false, now);
    assert_eq!(
        (drawn(&table), chosen(&table)),
        (vec!["1+".to_owned()], Some(1))
    );
    assert_eq!(table.set_how(how(View::List), now), Some(Lost::Unseen));
    assert_eq!(drawn(&table), ["3"]);
    table.set_how(how(View::Tree), now);
    table.look_for(None, now);
    assert_eq!(drawn(&table), before);

    table.set_how(how(View::Groups), now);
    table.press(&group_of(&table));
    table.look_for(look("5"), now);
    assert_eq!(drawn(&table), ["a.exex3-", ">5"]);
    assert_eq!(table.rows()[0].seen, Seen::Members(1));
    assert_eq!(chosen(&table), Some(0), "the group is still there");
    assert_eq!(table.look_for(look("b.exe"), now), Some(Lost::Unseen));
    table.look_for(look("nothing"), now);
    let later = now + Duration::from_secs(1);
    assert!(table.rows().is_empty() && table.go(Go::By(1), later).is_none());
    table.look_for(None, now);
    assert_eq!(drawn(&table), ["1", "a.exex3+", "4"]);
}

#[test]
fn what_is_not_looked_for_any_more_is_let_go_as_it_changes() {
    let now = Instant::now();
    let mut table = table(View::List, family());
    let titled = |title| {
        let mut all = family();
        all[3].of.title = Shown::Value(outside(title));
        Some(snapshot(all))
    };
    table.take(titled("find me"), false, now);
    table.look_for(Query::new("find", false), now);
    assert!(table.press(&key(4)));
    assert_eq!(table.take(titled("find you"), false, now), None);
    assert_eq!(table.take(titled("gone"), false, now), Some(Lost::Unseen));
}

#[test]
fn what_is_found_is_counted_while_the_rows_stay() {
    let now = Instant::now();
    let mut table = table(View::List, family());
    table.look_for(Query::new("a.exe", false), now);
    table.press(&key(3));
    let mut all = family();
    all[2].of.name = Arc::new(outside("other.exe"));
    details(&mut all[2], |d| d.path = Shown::Reading);
    all.remove(1);
    assert_eq!(
        table.take(Some(snapshot(all)), true, now),
        Some(Lost::Unseen)
    );
    assert_eq!(drawn(&table), ["2!", "3", "5"]);
    assert_eq!((table.count(), chosen(&table)), ((1, 4), None));
    assert_eq!(table.rows()[1].seen, Seen::Above);
    assert!(!table.press(&key(3)));
    assert_eq!(table.why_not(&key(3)), Lost::Unseen);
}

#[test]
fn a_group_that_comes_back_can_be_chosen_and_one_that_is_new_is_closed() {
    let now = Instant::now();
    let mut table = table(View::Groups, family());
    let others = |with: &[u32]| {
        let all = family().into_iter();
        let all = all.filter(|e| [1, 4].contains(&e.id().pid) || with.contains(&e.id().pid));
        Some(snapshot(all.collect()))
    };
    table.take(others(&[]), true, now);
    assert!(table.rows()[1].has_ended);
    table.take(others(&[2, 3]), true, now);
    let group = group_of(&table);
    assert!(table.press(&group));

    let mut table = self::table(View::Groups, family());
    table.take(others(&[2]), false, now);
    table.open_all(true, now);
    table.take(Some(snapshot(family())), false, now);
    assert_eq!(drawn(&table), ["1", "a.exex3+", "4"]);
}

#[test]
fn a_parent_is_brought_into_sight_from_wherever() {
    let now = Instant::now();
    let mut table = table(View::Groups, family());
    table.look_for(Query::new("b.exe", false), now);
    assert!(table.choose_one(&id(2), now));
    assert_eq!(drawn(&table), ["1", "a.exex3-", ">2", ">3", ">5", "4"]);
    assert_eq!(
        (table.at(), chosen(&table), table.is_looking()),
        (2, Some(2), false)
    );
    assert!(!table.choose_one(&id(77), now));
    assert_eq!(chosen(&table), None);
}

#[test]
fn the_keyboard_goes_everywhere_and_chooses_what_it_can() {
    let now = Instant::now() + Duration::from_secs(1);
    let mut all = family();
    all[3].of.id.created = None;
    let mut table = table(View::Tree, all.clone());
    // 4 cannot be told from the next with its number.
    let unknown = Key::Process(*all[3].id());
    assert_eq!(table.go(Go::First, now), Some(true));
    assert_eq!(table.go(Go::Last, now), Some(false));
    assert_eq!((table.at(), chosen(&table)), (4, None));
    assert_eq!(table.go(Go::By(-2), now), Some(true));
    assert_eq!(chosen(&table), Some(3));
    assert!(!table.press(&unknown));
    assert_eq!(chosen(&table), None);
    let left = |table: &mut Table, right| {
        let done = table.aside(right, now);
        table.before = None;
        (done, chosen(table), table.rows().len())
    };
    table.go(Go::First, now);
    assert_eq!(left(&mut table, true), (true, Some(2), 5));
    assert_eq!(left(&mut table, true), (true, Some(3), 5));
    assert_eq!(left(&mut table, true), (false, Some(3), 5));
    assert_eq!(left(&mut table, false), (true, Some(2), 5));
    assert_eq!(left(&mut table, false), (true, Some(2), 4));
    assert_eq!(left(&mut table, false), (true, Some(1), 4));
    assert_eq!(left(&mut table, false), (true, Some(1), 2));
    assert_eq!(left(&mut table, false), (false, Some(1), 2));
}

#[test]
fn one_that_is_hidden_by_its_group_stays_chosen_and_the_keyboard_is_at_the_group() {
    let now = Instant::now();
    let mut table = table(
        View::Groups,
        vec![entry(1, "a.exe", 0), entry(4, "b.exe", 0)],
    );
    table.press(&key(1));
    let all = vec![
        entry(1, "a.exe", 0),
        entry(2, "a.exe", 0),
        entry(4, "b.exe", 0),
    ];
    assert_eq!(table.take(Some(snapshot(all)), false, now), None);
    assert_eq!(drawn(&table), ["a.exex2+", "4"]);
    assert_eq!((chosen(&table), table.at()), (Some(1), 0));
    assert!(matches!(table.chosen_one(), Some(Of::Process(_))));
}

#[test]
fn a_key_that_is_pressed_as_the_rows_move_is_for_those_that_were_seen() {
    let now = Instant::now();
    let mut table = table(View::List, family());
    table.press(&key(2));
    let falling = How {
        falling: true,
        ..PID
    };
    table.set_how(falling, now);
    // 5 4 3 2 1 now, and 1 2 3 4 5 on the screen.
    table.go(Go::By(1), now + Duration::from_millis(10));
    assert_eq!(chosen(&table), Some(3));
    // The same once more at once goes on from there.
    table.go(Go::By(1), now + Duration::from_millis(20));
    assert_eq!(chosen(&table), Some(4));
    table.go(Go::By(1), now + Duration::from_secs(1));
    assert_eq!(chosen(&table), Some(3));

    // From where the keyboard was, although that one is gone.
    let now = now + Duration::from_secs(2);
    let mut table = self::table(View::List, family());
    table.press(&key(2));
    let without = |pid| {
        let all = family().into_iter().filter(|e| e.id().pid != pid);
        Some(snapshot(all.collect()))
    };
    table.take(without(2), false, now);
    assert_eq!(table.row_seen(now).unwrap().key, key(2));
    assert_eq!(table.why_not(&key(2)), Lost::Ended);
    table.go(Go::By(1), now + Duration::from_millis(10));
    assert_eq!(chosen(&table), Some(3));
}

#[test]
fn a_key_after_one_that_is_new_was_pressed_is_for_that_one() {
    let now = Instant::now();
    let mut table = table(View::List, family());
    table.press(&key(2));
    let mut all = family();
    all.push(entry(6, "new.exe", 0));
    table.take(Some(snapshot(all)), false, now);
    assert!(table.press(&key(6)));
    assert_eq!(table.row_seen(now).unwrap().key, key(6));
    table.go(Go::By(-1), now);
    assert_eq!(chosen(&table), Some(5));

    // Nothing is known of what was there a moment ago, and that is not that it ended.
    table.take(None, false, now);
    assert_eq!(table.row_seen(now).unwrap().key, key(5));
    assert!(!table.press(&key(5)));
    assert_eq!(table.why_not(&key(5)), Lost::Unsure);
}

#[test]
fn one_that_is_not_to_be_told_from_another_is_let_go() {
    let now = Instant::now();
    for is_still in [true, false] {
        let mut table = table(View::List, family());
        table.press(&key(2));
        let mut all = family();
        all[1].of.id.created = None;
        let lost = table.take(Some(snapshot(all)), is_still, now);
        assert_eq!((lost, chosen(&table)), (Some(Lost::Unsure), None));
        assert!(!table.rows()[1].can_be_chosen());
        table.take(Some(snapshot(family())), is_still, now);
        assert_eq!(chosen(&table), None);
    }
}

#[test]
fn nothing_is_shown_of_what_is_not_known_and_the_chosen_one_comes_back() {
    let now = Instant::now();
    let mut table = table(View::List, family());
    table.press(&key(2));
    assert_eq!(table.take(None, true, now), None);
    assert!(table.rows().is_empty() && table.chosen_one().is_none());
    assert_eq!(table.take(Some(snapshot(family())), true, now), None);
    assert_eq!((table.rows().len(), chosen(&table)), (5, Some(2)));
    table.look_for(Query::new("a.exe", false), now);
    assert_eq!(table.count(), (3, 5));
    table.take(None, false, now);
    assert_eq!(table.count(), (0, 0));
}

/// Three times over, each order of thousands is far below what a person waits for (SM-EDGE-404).
#[test]
fn thousands_of_one_path_are_put_in_order_in_no_time() {
    let mut all: Vec<_> = (1..=2000).map(|n| entry(n, "many.exe", n / 2)).collect();
    for (n, of) in all.iter_mut().enumerate() {
        of.of.processor = Shown::Value((n * 7 % 13) as f64 / 100.);
    }
    let all = snapshot(all);
    let mut table = Table::new(How {
        sort: Field::Processor,
        falling: true,
        ..how(View::Groups)
    });
    let began = Instant::now();
    for view in [View::Groups, View::List, View::Tree] {
        let now = Instant::now();
        table.take(Some(all.clone()), false, now);
        table.set_how(
            How {
                view,
                ..table.how()
            },
            now,
        );
        table.open_all(true, now);
        table.press(&key(1500));
        table.look_for(Query::new("MANY", true), now);
        table.look_for(None, now);
        assert_eq!(table.chosen(), Some(&key(1500)));
    }
    let took = began.elapsed();
    eprintln!("{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
}

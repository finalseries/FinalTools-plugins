use super::*;

fn three_pictures() -> ImageGen {
    let mut p = ready();
    for (i, job) in presses(&mut p, 3).iter().enumerate() {
        make(&mut p, job.request, &png(400 + i as u32, 12), i as u32);
    }
    p
}

fn sent_large(out: &Sent) -> &[u8] {
    let [(FromPlugin::Picture { picture }, bytes), (FromPlugin::Ui { .. }, _)] = &out[..] else {
        panic!("expected one picture followed by the panel");
    };
    assert_eq!(*picture, LARGE);
    bytes
}

#[test]
fn only_the_previous_preview_is_shared_when_switching_back() {
    let mut p = three_pictures();
    let first = Arc::downgrade(p.entries[2].preview.as_ref().unwrap());
    assert_eq!(first.strong_count(), 2, "the entry and Pictures share it");
    let second = look(&mut p, 1);
    assert_eq!(first.strong_count(), 1);
    let back = look(&mut p, 2);
    let original = first.upgrade().unwrap();
    assert!(Arc::ptr_eq(
        &original,
        p.entries[2].preview.as_ref().unwrap()
    ));
    assert_eq!(sent_large(&back), original.as_ref());
    assert_ne!(sent_large(&second), sent_large(&back));
    assert!(matches!(&look(&mut p, 2)[..], [(FromPlugin::Ui { .. }, _)]));
    let previous = Arc::downgrade(p.entries[1].preview.as_ref().unwrap());
    look(&mut p, 0);
    assert!(previous.upgrade().is_none());
    assert_eq!(sent_large(&look(&mut p, 1)), sent_large(&second));
}

#[test]
fn letting_go_of_the_original_also_releases_the_previous_preview() {
    let mut p = three_pictures();
    look(&mut p, 1);
    let oldest = &p.entries[2];
    let original = Rc::downgrade(oldest.bytes.as_ref().unwrap());
    let preview = Arc::downgrade(oldest.preview.as_ref().unwrap());
    let remaining = HELD_BUDGET - p.entries[1].bytes.as_ref().unwrap().len();
    Rc::get_mut(p.entries[0].bytes.as_mut().unwrap())
        .unwrap()
        .resize(remaining, 0);
    p.let_go();
    assert!(original.upgrade().is_none() && preview.upgrade().is_none());
    assert!(p.entries[1].bytes.is_some());
    assert!(matches!(&look(&mut p, 2)[..], [(FromPlugin::Ui { .. }, _)]));
    let tree = p.tree();
    let shown = &tree.find("shown").unwrap().kind;
    assert!(
        matches!(shown, Kind::Picture { picture: Picture::Sent { picture }, .. } if Some(*picture) == p.entries[2].icon)
    );
}

#[test]
fn the_same_thumbnail_serves_the_gallery_and_a_reference_until_both_are_gone() {
    let mut p = three_pictures();
    let thumb = Arc::downgrade(p.entries[2].thumb.as_ref().unwrap());
    assert_eq!(thumb.strong_count(), 2, "the entry and its gallery icon");
    act(&mut p, "go_on");
    assert_eq!(thumb.strong_count(), 3, "also the reference icon");
    act(&mut p, "remove");
    assert_eq!(thumb.strong_count(), 1);
    press(&mut p, "references", 0, "remove");
    assert!(thumb.upgrade().is_none());
}

#[test]
fn removing_or_clearing_an_entry_drops_its_preview_even_if_the_icon_is_reused() {
    let mut p = three_pictures();
    let icon = p.entries[2].icon;
    let removed = Arc::downgrade(p.entries[2].preview.as_ref().unwrap());
    act(&mut p, "remove");
    assert!(removed.upgrade().is_none());
    let job = presses(&mut p, 1)[0].request;
    make(&mut p, job, &png(77, 23), 4);
    assert_eq!(p.entries[0].icon, icon);
    assert_eq!(
        picture::size(p.entries[0].preview.as_ref().unwrap()),
        Some((77, 23))
    );
    look(&mut p, 1);
    let previous = Arc::downgrade(p.entries[0].preview.as_ref().unwrap());
    click(&mut p, "clear");
    click(&mut p, "clear");
    assert!(previous.upgrade().is_none());
}

#[test]
fn the_previous_preview_leaves_with_the_oldest_file() {
    let mut p = ready();
    let image = png(8, 8);
    for file in 0..MAX_ENTRIES as u32 {
        let job = presses(&mut p, 1)[0].request;
        make(&mut p, job, &image, file);
    }
    click(&mut p, "all");
    look(&mut p, MAX_ENTRIES - 1);
    let previous = Arc::downgrade(p.entries.last().unwrap().preview.as_ref().unwrap());
    let thumb = Arc::downgrade(p.entries.last().unwrap().thumb.as_ref().unwrap());
    let job = presses(&mut p, 1)[0].request;
    make(&mut p, job, &image, 99);
    assert_eq!(p.entries.len(), MAX_ENTRIES);
    assert!(previous.upgrade().is_none());
    assert!(thumb.upgrade().is_none());
}

#[test]
fn cancelling_a_write_leaves_the_original_available_for_another_save() {
    let mut p = three_pictures();
    let request = presses(&mut p, 1)[0].request;
    let out = answer(&mut p, request, 200, vec![], &picture_answer(&png(500, 24)));
    let (request, _, bytes) = written(&out).unwrap();
    tell(
        &mut p,
        ToPlugin::Written {
            request,
            outcome: WriteOutcome::Declined,
        },
        &[],
    );
    look(&mut p, 1);
    click(&mut p, "clear");
    click(&mut p, "clear");
    assert_eq!(p.entries.len(), 1);
    assert_eq!(picture::size(sent_large(&look(&mut p, 0))), Some((500, 24)));
    assert_eq!(written(&act(&mut p, "save")).unwrap().2, bytes);
}

#[test]
fn closing_and_restoring_keeps_only_thumbnails() {
    let mut p = three_pictures();
    look(&mut p, 0);
    let previous = Arc::downgrade(p.entries[2].preview.as_ref().unwrap());
    let record = p.last_record.clone();
    tell(&mut p, ToPlugin::Close, &[]);
    assert!(previous.upgrade().is_none());
    let (mut restored, _) = open(
        RecordOutcome::Data {
            size: record.len() as u64,
        },
        &record,
    );
    assert!(restored.entries.iter().all(|e| e.preview.is_none()));
    let thumb = Arc::downgrade(restored.entries[2].thumb.as_ref().unwrap());
    assert_eq!(thumb.strong_count(), 2);
    assert_eq!(restored.record(), record);
    assert!(matches!(
        &look(&mut restored, 2)[..],
        [(FromPlugin::Ui { .. }, _)]
    ));
    click(&mut restored, "clear");
    click(&mut restored, "clear");
    assert!(thumb.upgrade().is_none());
}

use super::*;

/// Is no picture, and none here looks.
const COVER: &[u8] = b"\xFF\xD8\xFF\xE0picture";

fn of(bytes: &[u8], container: Container) -> Tags {
    read(&mut &bytes[..], container).unwrap()
}

fn named(tags: &Tags) -> (Option<&str>, Option<&str>) {
    (tags.title.as_deref(), tags.artist.as_deref())
}

const BOTH: (Option<&str>, Option<&str>) = (Some("歌"), Some("某人"));

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn sevens(n: usize) -> [u8; 4] {
    [21, 14, 7, 0].map(|by| (n >> by & 127) as u8)
}

fn id3(version: u8, flags: u8, frames: &[(&[u8], u8, Vec<u8>)]) -> Vec<u8> {
    let mut all = Vec::new();
    for (name, how, body) in frames {
        all.extend(*name);
        match version {
            2 => all.extend(&(body.len() as u32).to_be_bytes()[1..]),
            3 => all.extend((body.len() as u32).to_be_bytes()),
            _ => all.extend(sevens(body.len())),
        }
        if version > 2 {
            all.extend([0, *how]);
        }
        all.extend(body);
    }
    all.extend([0; 32]);
    let mut tag = vec![b'I', b'D', b'3', version, 0, flags];
    tag.extend(sevens(all.len()));
    tag.extend(all);
    tag
}

fn attached(kind: u8, picture: &[u8]) -> Vec<u8> {
    [b"\0image/jpeg\0", &[kind][..], b"front\0", picture].concat()
}

#[test]
fn every_age_of_the_tag_of_mp3_is_read() {
    let wide = [&[1, 0xFF, 0xFE][..], &utf16("歌")].concat();
    let plain = [&[3][..], "某人".as_bytes()].concat();
    let new = |version| {
        let frames: [(&[u8], u8, Vec<u8>); 3] = [
            (b"TIT2", 0, wide.clone()),
            (b"TPE1", 0, plain.clone()),
            (b"APIC", 0, attached(3, COVER)),
        ];
        of(&id3(version, 0, &frames), Container::Mp3)
    };
    let old = [&b"\0JPG\x03\0"[..], COVER].concat();
    let old: [(&[u8], u8, Vec<u8>); 3] = [
        (b"TT2", 0, wide.clone()),
        (b"TP1", 0, plain.clone()),
        (b"PIC", 0, old),
    ];
    for tags in [new(3), new(4), of(&id3(2, 0, &old), Container::Mp3)] {
        assert_eq!(named(&tags), BOTH);
        assert_eq!(tags.cover.as_deref(), Some(COVER));
    }
    // The oldest is at the end.
    let mut last = vec![0; 500];
    last.extend(b"TAG");
    last.extend(b"Song\0\0");
    last.resize(500 + 33, 0);
    last.extend(b"Somebody");
    last.resize(500 + 128, 0);
    let tags = of(&last, Container::Mp3);
    assert_eq!(named(&tags), (Some("Song"), Some("Somebody")));
}

#[test]
fn what_is_kept_apart_is_joined_and_what_is_hidden_is_left() {
    let apart = b"\xFF\0\xD8\xFF\0\xE0picture";
    let picture: [(&[u8], u8, Vec<u8>); 1] = [(b"APIC", 2, attached(0, apart))];
    let tags = of(&id3(4, 0, &picture), Container::Mp3);
    assert_eq!(tags.cover.as_deref(), Some(COVER));
    let whole: [(&[u8], u8, Vec<u8>); 1] = [(b"APIC", 0, attached(0, COVER))];
    let mut whole = id3(3, 0x80, &whole);
    let at = whole.windows(2).position(|w| w == b"\xFF\xD8").unwrap();
    whole.insert(at + 1, 0);
    let at = whole.windows(2).position(|w| w == b"\xFF\xE0").unwrap();
    whole.insert(at + 1, 0);
    let length = sevens(whole.len() - 10);
    whole[6..10].copy_from_slice(&length);
    assert_eq!(of(&whole, Container::Mp3).cover.as_deref(), Some(COVER));
    // One of a group says of which first, and then how long it is.
    let title = [&[3][..], "歌".as_bytes()].concat();
    let grouped = |before: &[u8]| [before, &title].concat();
    for (version, how, body) in [
        (3, 0x20, grouped(&[9])),
        (4, 0x40, grouped(&[9])),
        (4, 0x01, grouped(&[0, 0, 0, 4])),
        (4, 0x41, grouped(&[9, 0, 0, 0, 4])),
    ] {
        let tags = of(&id3(version, 0, &[(b"TIT2", how, body)]), Container::Mp3);
        assert_eq!(tags.title.as_deref(), Some("歌"), "{version} {how}");
    }
    // Compressed or encrypted, or somewhere else.
    let elsewhere = b"\0-->\0\x03\0https://example.com/a.jpg".to_vec();
    for (version, how, body) in [
        (3, 0x80, attached(3, COVER)),
        (3, 0x40, attached(3, COVER)),
        (4, 0x08, attached(3, COVER)),
        (4, 0x04, attached(3, COVER)),
        (4, 0, elsewhere),
    ] {
        let tags = of(&id3(version, 0, &[(b"APIC", how, body)]), Container::Mp3);
        assert_eq!(tags.cover, None, "{version} {how}");
    }
}

#[test]
fn the_front_is_taken_before_anything_else() {
    let frames: [(&[u8], u8, Vec<u8>); 4] = [
        (b"APIC", 0, attached(4, b"back")),
        (b"APIC", 0, attached(3, COVER)),
        (b"APIC", 0, attached(3, b"another")),
        (b"TPE1", 0, b"\x03A\0B\0".to_vec()),
    ];
    let tags = of(&id3(4, 0, &frames), Container::Mp3);
    assert_eq!(tags.cover.as_deref(), Some(COVER));
    assert_eq!(tags.artist.as_deref(), Some("A / B"));
}

fn sized(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_le_bytes(), bytes].concat()
}

fn vorbis(more: &[String]) -> Vec<u8> {
    let mut all = sized(b"nobody");
    let mut every = vec!["title=歌".to_owned(), "ARTIST=某人".to_owned()];
    every.extend(more.iter().cloned());
    all.extend((every.len() as u32).to_le_bytes());
    every
        .iter()
        .for_each(|one| all.extend(sized(one.as_bytes())));
    all
}

fn block(kind: u32, picture: &[u8]) -> Vec<u8> {
    let mut all = kind.to_be_bytes().to_vec();
    for text in [&b"image/png"[..], b"front"] {
        all.extend((text.len() as u32).to_be_bytes());
        all.extend(text);
    }
    all.extend([0; 16]);
    all.extend((picture.len() as u32).to_be_bytes());
    all.extend(picture);
    all
}

fn encoded(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut to = String::new();
    for three in bytes.chunks(3) {
        let all = (0..3).fold(0, |n, i| n << 8 | u32::from(*three.get(i).unwrap_or(&0)));
        for i in 0..4 {
            let letter = LETTERS[(all >> (18 - 6 * i) & 63) as usize];
            to.push(if i > three.len() { '=' } else { letter.into() });
        }
    }
    to
}

#[test]
fn picture_text_stops_at_the_first_padding_byte() {
    let bytes: Vec<u8> = (0..=255).collect();
    for n in 0..=bytes.len() {
        let text = encoded(&bytes[..n]);
        for input in [text.as_str(), text.trim_end_matches('=')] {
            assert_eq!(sixty_four(input.as_bytes()).as_deref(), Some(&bytes[..n]));
        }
    }
    for text in ["Zm9vZ", "Zm9v=!!!", "Zm9vZ=!!"] {
        assert_eq!(sixty_four(text.as_bytes()), Some(b"foo".to_vec()));
    }
    assert_eq!(sixty_four(b"Zm9vZh=!"), Some(b"foof".to_vec()));
    for text in [b"!m9v", b"Z 9v", b"Zm\n=", b"Zm9\xff"] {
        assert_eq!(sixty_four(text), None);
    }
    assert_eq!(sixty_four(b"Zm9vZ!"), None);
}

#[test]
fn flac_and_ogg_have_the_same_words() {
    let mut flac = b"fLaC".to_vec();
    for (kind, body) in [
        (0, vec![0; 34]),
        (4, vorbis(&[])),
        (6, block(4, b"back")),
        (6 | 128, block(3, COVER)),
    ] {
        flac.push(kind);
        flac.extend(&(body.len() as u32).to_be_bytes()[1..]);
        flac.extend(body);
    }
    let tags = of(&flac, Container::Flac);
    assert_eq!((named(&tags), tags.cover.as_deref()), (BOTH, Some(COVER)));
    let behind = [id3(3, 0, &[]), flac].concat();
    assert_eq!(named(&of(&behind, Container::Flac)), BOTH);

    // Longer than a page, with a page of something else between.
    let long = [COVER, &[7; 70_000]].concat();
    let picture = format!("METADATA_BLOCK_PICTURE={}", encoded(&block(3, &long)));
    let packet = [&b"OpusTags"[..], &vorbis(&[picture])].concat();
    let page = |stream: u8, body: &[u8], ends: bool| {
        let mut page = b"OggS\0\0".to_vec();
        page.extend([0; 8]);
        page.extend([stream; 4]);
        page.extend([0; 8]);
        let mut laces = vec![255; body.len() / 255];
        if ends {
            laces.push((body.len() % 255) as u8);
        }
        page.push(laces.len() as u8);
        page.extend(laces);
        page.extend(body);
        page
    };
    let mut ogg = page(1, b"OpusHead", true);
    let pieces = packet.chunks(255 * 200).collect::<Vec<_>>();
    for (n, piece) in pieces.iter().enumerate() {
        ogg.extend(page(1, piece, n + 1 == pieces.len()));
        ogg.extend(page(2, b"another", true));
    }
    let tags = of(&ogg, Container::Ogg);
    assert_eq!(named(&tags), BOTH);
    assert_eq!(tags.cover, Some(long));
}

fn a_box(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let length = (body.len() as u32 + 8).to_be_bytes();
    [&length[..], name, body].concat()
}

fn track(kind: &[u8; 4], coded: &[u8; 4], flags: u8) -> Vec<u8> {
    let header = a_box(b"tkhd", &[0, 0, 0, flags, 0, 0]);
    let handler = a_box(b"hdlr", &[&[0; 8][..], kind].concat());
    let list = a_box(b"stsd", &[&[0; 12][..], coded].concat());
    let media = a_box(b"minf", &a_box(b"stbl", &list));
    let media = a_box(b"mdia", &[handler, media].concat());
    a_box(b"trak", &[header, media].concat())
}

#[test]
fn mp4_says_what_is_in_it_wherever_that_is() {
    let data = |body: &[u8]| a_box(b"data", &[&[0; 8][..], body].concat());
    let list = [
        a_box(b"\xA9nam", &data("歌".as_bytes())),
        a_box(b"\xA9ART", &data("某人".as_bytes())),
        a_box(b"covr", &data(COVER)),
    ];
    let list = a_box(b"ilst", &list.concat());
    let handler = a_box(b"hdlr", &[0; 24]);
    for before in [&[0; 4][..], &[]] {
        let meta = a_box(b"meta", &[before, &handler, &list].concat());
        let tracks = [
            track(b"vide", b"avc1", 3),
            track(b"soun", b"mp4a", 2),
            track(b"soun", b"mp4a", 3),
        ];
        let inside = [tracks.concat(), a_box(b"udta", &meta)].concat();
        let mut file = a_box(b"ftyp", b"isom");
        // As long as only the longer number says.
        file.extend(b"\0\0\0\x01mdat");
        file.extend(5_016_u64.to_be_bytes());
        file.resize(file.len() + 5_000, 0);
        file.extend(a_box(b"moov", &inside));
        let tags = of(&file, Container::Mp4);
        assert_eq!((named(&tags), tags.cover.as_deref()), (BOTH, Some(COVER)));
        assert_eq!(tags.sounds, [false, true]);
        assert!(tags.has_picture && !tags.is_protected);
    }
    for coded in [b"encv", b"enca", b"drms"] {
        let file = a_box(b"moov", &track(b"soun", coded, 1));
        assert!(of(&file, Container::Mp4).is_protected);
    }
}

fn object(id: [u8; 16], body: &[u8]) -> Vec<u8> {
    let length = (body.len() as u64 + 24).to_le_bytes();
    [&id[..], &length, body].concat()
}

#[test]
fn wma_says_who_it_is_by_and_whether_it_is_protected() {
    let (title, artist) = (utf16("歌\0"), utf16("某人\0"));
    let mut words = Vec::new();
    for length in [title.len(), artist.len(), 0, 0, 0] {
        words.extend((length as u16).to_le_bytes());
    }
    words.extend([title, artist].concat());
    let mut value = vec![3];
    value.extend((COVER.len() as u32).to_le_bytes());
    value.extend(utf16("image/jpeg\0front\0"));
    value.extend(COVER);
    let name = utf16("WM/Picture\0");
    let mut more = 1_u16.to_le_bytes().to_vec();
    more.extend((name.len() as u16).to_le_bytes());
    more.extend(&name);
    more.extend([1, 0]);
    more.extend((value.len() as u16).to_le_bytes());
    more.extend(&value);
    // The same where there is room for a longer one.
    let mut library = 1_u16.to_le_bytes().to_vec();
    library.extend([0; 4]);
    library.extend((name.len() as u16).to_le_bytes());
    library.extend([1, 0]);
    library.extend((value.len() as u32).to_le_bytes());
    library.extend([&name[..], &value].concat());
    let library = object(
        HEADER_MORE,
        &[&[0; 22], &object(LIBRARY, &library)[..]].concat(),
    );
    for picture in [object(DESCRIBED_MORE, &more), library] {
        let sound = object(STREAM, &SOUND);
        let inside = [object(DESCRIBED, &words), sound, picture].concat();
        let file = object([0x30; 16], &[&[0; 6], &inside[..]].concat());
        let tags = of(&file, Container::Asf);
        assert_eq!((named(&tags), tags.cover.as_deref()), (BOTH, Some(COVER)));
        assert!(!tags.is_protected && !tags.has_picture && tags.sounds.len() == 1);
    }
    for id in [ENCRYPTED, ENCRYPTED_MORE] {
        let file = object([0x30; 16], &[&[0; 6], &object(id, b"")[..]].concat());
        assert!(of(&file, Container::Asf).is_protected);
    }
}

#[test]
fn wav_has_a_list_or_the_tag_of_mp3() {
    let piece = |name: &[u8], body: &[u8]| {
        let odd = &[0][..body.len() % 2];
        [name, &sized(body), odd].concat()
    };
    let words = [
        &b"INFO"[..],
        &piece(b"IART", "某人".as_bytes()),
        &piece(b"INAM", "歌\0\0".as_bytes()),
    ];
    let tag = [&[3][..], "歌".as_bytes()].concat();
    let whole = |more: Vec<u8>| {
        let format = piece(b"fmt ", &[0; 17]);
        [&b"RIFF\0\0\0\0WAVE"[..], &format, &more].concat()
    };
    let tags = of(&whole(piece(b"LIST", &words.concat())), Container::Wave);
    assert_eq!(named(&tags), BOTH);
    let tag = id3(4, 0, &[(b"TIT2", 0, tag)]);
    let tags = of(&whole(piece(b"id3 ", &tag)), Container::Wave);
    assert_eq!(tags.title.as_deref(), Some("歌"));
}

fn an_element(id: &[u8], body: &[u8]) -> Vec<u8> {
    let length = (1 << 28 | body.len() as u32).to_be_bytes();
    [id, &length, body].concat()
}

#[test]
fn mkv_says_which_sound_is_to_be_heard() {
    let track = |kind: u8, more: &[u8]| {
        an_element(&[0xAE], &[&an_element(&[0x83], &[kind])[..], more].concat())
    };
    let off = an_element(&[0x88], &[0]);
    let locked = an_element(&[0x50, 0x35], b"");
    let locked = an_element(&[0x6D, 0x80], &an_element(&[0x62, 0x40], &locked));
    for is_locked in [false, true] {
        let mut tracks = [track(1, b""), track(2, &off), track(2, b"")].concat();
        if is_locked {
            tracks.extend(track(1, &locked));
        }
        let title = an_element(&[0x7B, 0xA9], "歌".as_bytes());
        let mut file = an_element(&[0x1A, 0x45, 0xDF, 0xA3], b"head");
        // Of a length nobody knew when it began.
        file.extend([0x18, 0x53, 0x80, 0x67, 1, 255, 255, 255, 255, 255, 255, 255]);
        file.extend(an_element(&[0xEC], &[0; 300]));
        file.extend(an_element(&[0x15, 0x49, 0xA9, 0x66], &title));
        file.extend(an_element(&[0x16, 0x54, 0xAE, 0x6B], &tracks));
        let tags = of(&file, Container::Matroska);
        assert_eq!(tags.title.as_deref(), Some("歌"));
        assert_eq!(tags.sounds, [false, true]);
        assert!(tags.has_picture && tags.is_protected == is_locked);
    }
}

#[test]
fn ts_says_also_what_windows_does_not_know() {
    let packet = |id: u16, table: &[u8]| {
        let mut packet = vec![0x47, 0x40 | (id >> 8) as u8, id as u8, 0x10, 0];
        packet.extend(table);
        packet.resize(188, 0xFF);
        packet
    };
    let programs = packet(0, b"\0\xB0\x0D\0\0\0\0\0\0\x01\xE1\0\0\0\0\0");
    let of_kinds = |kinds: &[(u8, &[u8])]| {
        let mut list = b"\0\x01\0\0\0\xE1\0\xF0\0".to_vec();
        for (kind, said) in kinds {
            list.extend([*kind, 0xE1, 0, 0xF0, said.len() as u8]);
            list.extend(*said);
        }
        list.extend([0; 4]);
        let table = [&[2, 0xB0, list.len() as u8][..], &list].concat();
        let mut all = packet(9, b"\0");
        all.extend(&programs);
        all.extend(packet(0x100, &table));
        all.extend(packet(9, b"\0"));
        let tags = of(&all, Container::Transport);
        (tags.has_picture, tags.sounds.len())
    };
    assert_eq!(of_kinds(&[(0x1B, b""), (0x81, b"\x05\0")]), (true, 1));
    assert_eq!(
        of_kinds(&[(0x0F, b""), (6, b"\x6A\0"), (6, b"\x59\0")]),
        (false, 2)
    );
    let named = b"\x0A\x04eng\0\x6A\x01\0";
    let other = b"\x0A\x04eng\0\x59\0";
    let short = b"\x0A\x90eng\0\x6A";
    let cut = b"\x0A\x04eng\0\x6A\x01";
    let kinds: [(u8, &[u8]); 4] = [(6, named), (6, other), (6, short), (6, cut)];
    assert_eq!(of_kinds(&kinds), (false, 1));
    assert_eq!(of_kinds(&[]), (false, 0));
}

/// Whatever is in it, no length leads out of what there is.
#[test]
fn nothing_that_is_damaged_does_any_harm() {
    let samples: [(&[u8], Container); 7] = [
        (include_bytes!("../../samples/song.mp3"), Container::Mp3),
        (include_bytes!("../../samples/song.m4a"), Container::Mp4),
        (include_bytes!("../../samples/song.wma"), Container::Asf),
        (include_bytes!("../../samples/song.flac"), Container::Flac),
        (include_bytes!("../../samples/song.ogg"), Container::Ogg),
        (include_bytes!("../../samples/ac3.mkv"), Container::Matroska),
        (
            include_bytes!("../../samples/film.ts"),
            Container::Transport,
        ),
    ];
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut random = |most: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as usize % most
    };
    let kinds = [
        Container::Mp3,
        Container::Mp4,
        Container::Asf,
        Container::Flac,
        Container::Ogg,
        Container::Matroska,
        Container::Transport,
        Container::Wave,
    ];
    for (whole, container) in samples {
        // The numbers that lead anywhere are near the beginning, or for MP4 at the end.
        let mut bytes = whole.to_vec();
        for _ in 0..3_000 {
            bytes.clone_from_slice(whole);
            for _ in 0..1 + random(6) {
                let near = random(2_000.min(whole.len()));
                let at = if random(3) == 0 {
                    whole.len() - 1 - near
                } else {
                    near
                };
                bytes[at] = [0, 1, 0x7F, 0x80, 0xFF, random(256) as u8][random(6)];
            }
            let end = if random(4) == 0 {
                random(bytes.len())
            } else {
                bytes.len()
            };
            of(&bytes[..end], container);
        }
        for other in kinds {
            of(whole, other);
        }
    }
}

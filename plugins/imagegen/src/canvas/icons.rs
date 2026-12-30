//! The pictures on the buttons, from Lucide (`LICENSE-lucide`). They take the colour of the text beside them.

macro_rules! icons {
    ($($name:ident $inside:literal)+) => {
        $(pub const $name: &str = concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#,
            $inside,
            "</svg>"
        );)+
    };
}

icons! {
    WORDS r#"<path d="M4 7V5a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v2"/><path d="M9 20h6"/><path d="M12 4v16"/>"#
    PICTURE r#"<rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/>"#
    DRAW r#"<path d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z"/><path d="M20 3v4"/><path d="M22 5h-4"/><path d="M4 17v2"/><path d="M5 18H3"/>"#
    CLOSE r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#
    ADD r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#
    LESS r#"<path d="M5 12h14"/>"#
    DOWN r#"<path d="m6 9 6 6 6-6"/>"#
    LEFT r#"<path d="m15 18-6-6 6-6"/>"#
    RIGHT r#"<path d="m9 18 6-6-6-6"/>"#
    UNDO r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5 5.5 5.5 0 0 1-5.5 5.5H11"/>"#
    REDO r#"<path d="m15 14 5-5-5-5"/><path d="M20 9H9.5A5.5 5.5 0 0 0 4 14.5 5.5 5.5 0 0 0 9.5 20H13"/>"#
    FIT r#"<path d="M8 3H5a2 2 0 0 0-2 2v3"/><path d="M21 8V5a2 2 0 0 0-2-2h-3"/><path d="M3 16v3a2 2 0 0 0 2 2h3"/><path d="M16 21h3a2 2 0 0 0 2-2v-3"/>"#
    STOP r#"<rect x="6" y="6" width="12" height="12" rx="2" fill="black"/>"#
    CHECK r#"<path d="M20 6 9 17l-5-5"/>"#
}

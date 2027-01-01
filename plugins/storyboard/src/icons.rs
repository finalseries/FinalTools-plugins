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
    PEN r#"<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>"#
    ERASER r#"<path d="M21 21H8a2 2 0 0 1-1.42-.587l-3.994-3.999a2 2 0 0 1 0-2.828l10-10a2 2 0 0 1 2.829 0l5.999 6a2 2 0 0 1 0 2.828L12.834 21"/><path d="m5.082 11.09 8.828 8.828"/>"#
    CAMERA r#"<path d="M3 9h9V5l9 7-9 7v-4H3z"/>"#
    SUBJECT r#"<path d="m15 14 5-5-5-5"/><path d="M4 20v-7a4 4 0 0 1 4-4h12"/>"#
    FRAME r#"<path d="M8 3H5a2 2 0 0 0-2 2v3"/><path d="M21 8V5a2 2 0 0 0-2-2h-3"/><path d="M3 16v3a2 2 0 0 0 2 2h3"/><path d="M16 21h3a2 2 0 0 0 2-2v-3"/>"#
    LIGHT r#"<circle cx="7" cy="7" r="2.8" fill="black"/><path d="M7 1.500v1M7 11.500v1M1.500 7h1M3.100 3.100l.7.7M10.900 3.100l-.7.7M3.100 10.900l.7-.7"/><path d="m12 12 7 7"/><path d="M20 14v6h-6"/>"#
    LASSO r#"<path d="M7 22a5 5 0 0 1-2-4"/><path d="M3.300 14A6.800 6.800 0 0 1 2 10c0-4.400 4.500-8 10-8s10 3.600 10 8-4.500 8-10 8a12 12 0 0 1-5-1"/><path d="M5 18a2 2 0 1 0 0-4 2 2 0 0 0 0 4z"/>"#
    UNDO r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5 5.5 5.5 0 0 1-5.5 5.5H11"/>"#
    REDO r#"<path d="m15 14 5-5-5-5"/><path d="M20 9H9.5A5.5 5.5 0 0 0 4 14.5 5.5 5.5 0 0 0 9.5 20H13"/>"#
    DOWN r#"<path d="m6 9 6 6 6-6"/>"#
    CHEVRON_UP r#"<path d="m18 15-6-6-6 6"/>"#
    MORE r#"<path d="M5 12h.01M12 12h.01M19 12h.01" stroke-width="3"/>"#
    LEFT r#"<path d="m15 18-6-6 6-6"/>"#
    RIGHT r#"<path d="m9 18 6-6-6-6"/>"#
    HAND r#"<path d="M4.037 4.688a.495.495 0 0 1 .651-.651l16 6.5a.5.5 0 0 1-.063.947l-6.124 1.58a2 2 0 0 0-1.438 1.435l-1.579 6.126a.5.5 0 0 1-.947.063z"/>"#
    WORDS r#"<path d="M4 7V5a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v2"/><path d="M9 20h6"/><path d="M12 4v16"/>"#
    BACK r#"<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>"#
    ON r#"<path d="M5 12h14"/><path d="m12 5 7 7-7 7"/>"#
    ADD r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#
    LESS r#"<path d="M5 12h14"/>"#
    PLAY r#"<path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z" fill="black"/>"#
    PAUSE r#"<rect x="14" y="3" width="5" height="18" rx="1" fill="black"/><rect x="5" y="3" width="5" height="18" rx="1" fill="black"/>"#
    CHECK r#"<path d="M20 6 9 17l-5-5"/>"#
    EYE r#"<path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0"/><circle cx="12" cy="12" r="3"/>"#
    ALL r#"<path d="M4 5h7v6H4zM13 5h7v6h-7zM4 13h7v6H4zM13 13h7v6h-7z"/>"#
    ONE r#"<path d="M3.500 6h17v12h-17z"/>"#
    MIC r#"<path d="M12 19v3"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><rect x="9" y="2" width="6" height="13" rx="3"/>"#
    NOTE r#"<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>"#
    LOUD r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.400 1.400 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.400 1.400 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.364 18.364a9 9 0 0 0 0-12.728"/>"#
    OFF r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.400 1.400 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.400 1.400 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="m22 9-6 6"/><path d="m16 9 6 6"/>"#
    STOP r#"<rect x="5" y="5" width="14" height="14" rx="2" fill="black"/>"#
    UP r#"<path d="M12 20V5M6 11l6-6 6 6"/>"#
    FALL r#"<path d="M12 4v15M6 13l6 6 6-6"/>"#
}

/// How large somebody is seen, for [`crate::board::SIZES`].
macro_rules! people {
    ($($place:literal)+) => {
        [$(concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="36" viewBox="0 0 64 36"><g transform=""#,
            $place,
            r#"" fill="black" fill-rule="evenodd"><path d="M4.600-19a4.600 4.600 0 1 0-9.200 0 4.600 4.600 0 1 0 9.200 0zM-1.150-19.500a.55.55 0 1 1-1.100 0 .55.55 0 1 1 1.100 0zM2.250-19.500a.55.55 0 1 1-1.100 0 .55.55 0 1 1 1.100 0z"/><path d="M-2-14h4c4 0 6 3 6 7l1 11-2.500.5L5-4l-.5 24H.8L0 5l-.8 15h-3.700L-5-4l-1.500 8.500L-9 4l1-11c0-4 2-7 6-7z"/></g></svg>"#
        ),)+]
    };
}

pub const PEOPLE: [&str; 7] = people! {
    "translate(32 28) scale(.3)"
    "translate(32 24) scale(.5)"
    "translate(32 18.4) scale(.78)"
    "translate(32 37.4) scale(1.35)"
    "translate(32 53) scale(2)"
    "translate(32 77) scale(3)"
    "translate(32 178) scale(8)"
};

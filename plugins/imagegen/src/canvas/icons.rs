//! The pictures on the buttons, drawn for this window on a square of 20. They take the colour of the text beside them.

macro_rules! icons {
    ($($name:ident $inside:literal)+) => {
        $(pub const $name: &str = concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">"#,
            $inside,
            "</svg>"
        );)+
    };
}

icons! {
    LIBRARY r#"<rect x="2.5" y="4" width="15" height="12" rx="3"/><path d="M7.5 4v12"/>"#
    HEART r#"<path d="M10 16.5S3 12.6 3 7.9A3.7 3.7 0 0 1 10 6a3.7 3.7 0 0 1 7 1.9c0 4.7-7 8.6-7 8.6z"/>"#
    LIKED r#"<path fill="black" d="M10 16.5S3 12.6 3 7.9A3.7 3.7 0 0 1 10 6a3.7 3.7 0 0 1 7 1.9c0 4.7-7 8.6-7 8.6z"/>"#
    FIND r#"<circle cx="9" cy="9" r="5.5"/><path d="m13.2 13.2 3.8 3.8"/>"#
    ADD r#"<path d="M10 4v12M4 10h12"/>"#
    WORDS r#"<path d="M4 5.500V4h12v1.500M10 4v12M7.800 16h4.400"/>"#
    PICTURE r#"<rect x="2.5" y="3.5" width="15" height="13" rx="3"/><circle cx="7" cy="8" r="1.4"/><path d="m3 14.500 4-3.600 3 2.600 3.200-3.300 4 3.800"/>"#
    DRAW r#"<path d="M9 3.500c.6 3.900 1.900 5.200 5.800 5.800-3.900.6-5.200 1.900-5.800 5.800-.6-3.900-1.900-5.200-5.800-5.800 3.900-.6 5.200-1.900 5.800-5.800zM15.500 13v4M13.500 15h4"/>"#
    SEND r#"<path stroke-width="2.200" d="M10 16V4.500M5 9.500l5-5 5 5"/>"#
    STOP r#"<rect x="5" y="5" width="10" height="10" rx="2" fill="black"/>"#
    MORE r#"<path d="M4.500 10h.01M10 10h.01M15.500 10h.01" stroke-width="2.600"/>"#
    TRASH r#"<path d="M3.500 5.500h13M8 5.500V3.500h4v2M5 5.500l.8 11h8.400l.8-11M8.400 8.700v4.800M11.600 8.700v4.800"/>"#
    FULL r#"<path d="M11.500 3.500h5v5M8.500 16.500h-5v-5M16.200 3.800l-5 5M3.800 16.200l5-5"/>"#
    FOLDER r#"<path d="M2.500 6a2 2 0 0 1 2-2h3l2 2h6a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2h-11a2 2 0 0 1-2-2z"/>"#
    COPY r#"<rect x="7" y="7" width="10" height="10" rx="2.500"/><path d="M13 7V5.500A2.500 2.500 0 0 0 10.500 3h-5A2.500 2.500 0 0 0 3 5.500v5A2.500 2.500 0 0 0 5.500 13H7"/>"#
    CLOSE r#"<path d="m5 5 10 10M15 5 5 15"/>"#
    CHECK r#"<path stroke-width="2.200" d="m4 10.500 4 4 8-9"/>"#
    DOWN r#"<path d="m5 8 5 5 5-5"/>"#
    RIGHT r#"<path d="m8 5 5 5-5 5"/>"#
    BRUSH r#"<path d="M16.800 3.200a1.900 1.900 0 0 0-2.700 0L7.600 9.700l2.700 2.700 6.500-6.500a1.900 1.900 0 0 0 0-2.700zM7.400 11.200a2.600 2.600 0 0 0-3 2.500c0 1.300-.9 1.900-1.700 2.100 1.900 1.300 6.900 1.400 7-2.100a2.600 2.600 0 0 0-.4-1.500"/>"#
    BACK r#"<path d="M7.500 12 3.500 8l4-4M3.500 8h8.300a4.300 4.300 0 0 1 0 8.500H8.500"/>"#
    KEY r#"<circle cx="6.500" cy="13.500" r="3.500"/><path d="m9 11 7.500-7.500M13.500 6.500l2.500 2.500"/>"#
    TURNING r#"<path stroke-width="2.200" d="M10 3a7 7 0 1 1-6.700 5"/>"#
}

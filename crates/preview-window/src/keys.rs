//! What a key does while a preview has the focus.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Space,
    Enter,
    Esc,
    F3,
    F5,
    F11,
    Tab,
}

/// The character on a key of this number, whatever the keyboard or an input method makes of it: a digit, a capital letter,
/// `+`, `-`, `[` or `]`. <https://learn.microsoft.com/en-us/windows/win32/inputdev/virtual-key-codes>
pub fn character(code: u16) -> Option<char> {
    const DIGITS: u16 = b'0' as u16;
    Some(match code {
        0x30..=0x39 | 0x41..=0x5A => char::from(code as u8),
        // Of the keys beside the others.
        0x60..=0x69 => char::from((code - 0x60 + DIGITS) as u8),
        0x6B | 0xBB => '+',
        0x6D | 0xBD => '-',
        0xDB => '[',
        0xDD => ']',
        _ => return None,
    })
}

/// What has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// The content, or what is beside it.
    Content,
    Button,
    /// Text is written there.
    Field,
    /// The list beside the content.
    Side,
    /// One of the content's sliders.
    Slider,
}

/// What is open on top of the content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layers {
    /// Of the content's own: a field or a menu that closes by itself. Not one that is always there.
    pub own: bool,
    pub full: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Close,
    Open,
    /// The button that has the focus.
    Press,
    /// The entry of the list the keys are at.
    Pick,
    CloseLayer,
    LeaveFull,
    TurnFull,
    Reload,
    Next,
    Before,
    /// The next one of what is looked for, and the one before.
    Find,
    FindBefore,
    /// It is for whatever has the focus.
    Theirs,
    Nothing,
}

/// A key that went down. Enter does what it does when it comes up again: until then it would be typed into what it opened.
pub fn down(key: Key, focus: Focus, layers: Layers, again: bool, shift: bool) -> Does {
    match (key, focus) {
        (Key::Tab, _) if shift => Does::Before,
        (Key::Tab, _) => Does::Next,
        (Key::F3, _) | (Key::Enter, Focus::Field) if shift => Does::FindBefore,
        (Key::F3, _) | (Key::Enter, Focus::Field) => Does::Find,
        (Key::Space, Focus::Field) => Does::Theirs,
        // The button itself knows when it was let go of.
        (Key::Space, Focus::Button) => Does::Theirs,
        _ if again || (shift && key != Key::F5) => Does::Nothing,
        (Key::Space, Focus::Content | Focus::Side | Focus::Slider) => Does::Close,
        (Key::Enter, _) => Does::Nothing,
        (Key::Esc, _) if layers.own => Does::CloseLayer,
        (Key::Esc, _) if layers.full => Does::LeaveFull,
        (Key::Esc, _) => Does::Close,
        (Key::F5, _) => Does::Reload,
        (Key::F11, _) => Does::TurnFull,
    }
}

/// Enter came up, and went down while the same had the focus.
pub fn entered(focus: Focus) -> Does {
    match focus {
        Focus::Content => Does::Open,
        Focus::Button => Does::Press,
        Focus::Field => Does::Theirs,
        Focus::Side => Does::Pick,
        Focus::Slider => Does::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Layers = Layers {
        own: false,
        full: false,
    };

    fn first(key: Key, focus: Focus, layers: Layers) -> Does {
        down(key, focus, layers, false, false)
    }

    #[test]
    fn space_and_enter_are_what_has_the_focus_says() {
        assert_eq!(first(Key::Space, Focus::Content, NONE), Does::Close);
        assert_eq!(first(Key::Space, Focus::Button, NONE), Does::Theirs);
        assert_eq!(first(Key::Space, Focus::Field, NONE), Does::Theirs);
        assert_eq!(first(Key::Space, Focus::Side, NONE), Does::Close);
        assert_eq!(first(Key::Space, Focus::Slider, NONE), Does::Close);
        for focus in [Focus::Content, Focus::Button, Focus::Side, Focus::Slider] {
            assert_eq!(first(Key::Enter, focus, NONE), Does::Nothing);
        }
        assert_eq!(entered(Focus::Side), Does::Pick);
        assert_eq!(entered(Focus::Slider), Does::Nothing);
        assert_eq!(entered(Focus::Content), Does::Open);
        assert_eq!(entered(Focus::Button), Does::Press);
        assert_eq!(entered(Focus::Field), Does::Theirs);
        assert_eq!(first(Key::Enter, Focus::Field, NONE), Does::Find);
    }

    #[test]
    fn f3_looks_for_the_next_wherever_the_focus_is() {
        for focus in [Focus::Content, Focus::Button, Focus::Field] {
            assert_eq!(first(Key::F3, focus, NONE), Does::Find);
            // As long as it is held.
            assert_eq!(down(Key::F3, focus, NONE, true, true), Does::FindBefore);
        }
        let shifted = down(Key::Enter, Focus::Field, NONE, false, true);
        assert_eq!(shifted, Does::FindBefore);
    }

    #[test]
    fn esc_does_one_thing_at_a_time() {
        let mut layers = Layers {
            own: true,
            full: true,
        };
        for focus in [Focus::Content, Focus::Button, Focus::Field] {
            assert_eq!(first(Key::Esc, focus, layers), Does::CloseLayer);
        }
        layers.own = false;
        // Also in a field that cannot be closed.
        assert_eq!(first(Key::Esc, Focus::Field, layers), Does::LeaveFull);
        layers.full = false;
        assert_eq!(first(Key::Esc, Focus::Field, layers), Does::Close);
        // The list beside the content is no layer: it is there or not as the person likes it.
        assert_eq!(first(Key::Esc, Focus::Side, layers), Does::Close);
    }

    #[test]
    fn both_keys_of_a_character_are_that() {
        for (code, is) in [(0x30, '0'), (0x60, '0'), (0x31, '1'), (0x61, '1')] {
            assert_eq!(character(code), Some(is));
        }
        assert_eq!((character(0x6B), character(0xBB)), (Some('+'), Some('+')));
        assert_eq!((character(0x6D), character(0xBD)), (Some('-'), Some('-')));
        assert_eq!((character(0xDB), character(0xDD)), (Some('['), Some(']')));
        assert_eq!((character(0x43), character(0x69)), (Some('C'), Some('9')));
        for none in [0x20, 0x25, 0x3A, 0x40, 0x5B, 0x6A, 0x70, 0xBC] {
            assert_eq!(character(none), None);
        }
    }

    #[test]
    fn a_key_that_is_held_counts_once() {
        for key in [Key::Space, Key::Enter, Key::Esc, Key::F5, Key::F11] {
            assert_eq!(down(key, Focus::Content, NONE, true, false), Does::Nothing);
        }
        assert_eq!(down(Key::Tab, Focus::Field, NONE, true, false), Does::Next);
        assert_eq!(
            down(Key::Tab, Focus::Button, NONE, true, true),
            Does::Before
        );
        // A letter's own.
        assert_eq!(
            down(Key::Space, Focus::Field, NONE, true, true),
            Does::Theirs
        );
    }
}

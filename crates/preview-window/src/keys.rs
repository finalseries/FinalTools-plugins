//! What a key does while a preview has the focus.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Space,
    Enter,
    Esc,
    F5,
    F11,
    Tab,
}

/// What has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// The content, or what is beside it.
    Content,
    Button,
    /// Text is written there.
    Field,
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
    CloseLayer,
    LeaveFull,
    TurnFull,
    Reload,
    Next,
    Before,
    /// It is for whatever has the focus.
    Theirs,
    Nothing,
}

/// A key that went down. Enter does what it does when it comes up again: until then it would be typed into what it opened.
pub fn down(key: Key, focus: Focus, layers: Layers, again: bool, shift: bool) -> Does {
    match (key, focus) {
        (Key::Tab, _) if shift => Does::Before,
        (Key::Tab, _) => Does::Next,
        (Key::Space | Key::Enter, Focus::Field) => Does::Theirs,
        // The button itself knows when it was let go of.
        (Key::Space, Focus::Button) => Does::Theirs,
        _ if again || (shift && key != Key::F5) => Does::Nothing,
        (Key::Space, Focus::Content) => Does::Close,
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
        for focus in [Focus::Content, Focus::Button] {
            assert_eq!(first(Key::Enter, focus, NONE), Does::Nothing);
        }
        assert_eq!(entered(Focus::Content), Does::Open);
        assert_eq!(entered(Focus::Button), Does::Press);
        assert_eq!(entered(Focus::Field), Does::Theirs);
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

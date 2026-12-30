//! Whether somebody writes with a combination: with some layouts of a keyboard, Ctrl and Alt with a letter are a letter, too
//! (SM-EDGE-909).

use windows::Win32::UI::Input::KeyboardAndMouse::*;

use super::Keys;

/// What the combination writes with one of the layouts this person has. One without Ctrl writes nothing: with Alt alone it
/// is for the menus.
pub fn writes(keys: Keys) -> Option<String> {
    all()
        .into_iter()
        .find_map(|layout| with_layout(keys, layout))
}

fn all() -> Vec<HKL> {
    // SAFETY: the second call has a place for as many as the first said.
    unsafe {
        let count = GetKeyboardLayoutList(None).max(0) as usize;
        let mut all = vec![HKL::default(); count];
        let count = GetKeyboardLayoutList(Some(&mut all)).max(0) as usize;
        all.truncate(count);
        all
    }
}

fn with_layout(keys: Keys, layout: HKL) -> Option<String> {
    /// Leaves what was pressed before as it is, for the program that has the keyboard.
    const CHANGES_NOTHING: u32 = 1 << 2;
    let [ctrl, alt, shift] = keys.with();
    if !ctrl {
        return None;
    }
    let mut held = [0_u8; 256];
    for (is, which) in [
        (ctrl, [VK_CONTROL, VK_LCONTROL]),
        (alt, [VK_MENU, VK_RMENU]),
        (shift, [VK_SHIFT, VK_LSHIFT]),
    ] {
        if is {
            which.iter().for_each(|k| held[usize::from(k.0)] = 0x80);
        }
    }
    let key = u32::from(keys.key());
    held[key as usize] = 0x80;
    let mut out = [0_u16; 8];
    // SAFETY: the places are as long as Windows wants them and outlive the calls.
    let count = unsafe {
        let place = MapVirtualKeyExW(key, MAPVK_VK_TO_VSC, Some(layout));
        ToUnicodeEx(key, place, &held, &mut out, CHANGES_NOTHING, Some(layout))
    };
    // Less than nothing is an accent, which waits for the letter it is for.
    let count = match count {
        0 => return None,
        ..0 => 1,
        count => (count as usize).min(out.len()),
    };
    let text = String::from_utf16_lossy(&out[..count]);
    // Ctrl with a letter is one of the old signs for a machine, which nobody writes.
    let is_written = !text.is_empty() && !text.chars().any(char::is_control);
    is_written.then_some(text)
}

#[cfg(test)]
mod tests {
    use windows::core::w;

    use super::*;

    // Loading a layout may put it in the list of the person who is signed in.
    #[test]
    #[ignore = "only in a virtual machine"]
    fn a_layout_that_writes_with_ctrl_and_alt_is_found_out() {
        // SAFETY: the texts are written here.
        let load = |name| unsafe {
            LoadKeyboardLayoutW(
                name,
                ACTIVATE_KEYBOARD_LAYOUT_FLAGS(KLF_NOTELLSHELL.0 | KLF_SUBSTITUTE_OK.0),
            )
        };
        let Ok(german) = load(w!("00000407")) else {
            return println!("not here: the German layout");
        };
        let of = |with, key: u8| Keys::of(with, key.into()).unwrap();
        let both = [true, true, false];
        assert_eq!(with_layout(of(both, b'Q'), german).as_deref(), Some("@"));
        assert_eq!(with_layout(of(both, b'E'), german).as_deref(), Some("€"));
        assert_eq!(with_layout(of(both, b'K'), german), None);
        assert_eq!(with_layout(of([true, false, true], b'Q'), german), None);
        assert_eq!(with_layout(of([false, true, true], b'Q'), german), None);
        // SAFETY: loaded above.
        let _ = unsafe { UnloadKeyboardLayout(german) };
    }
}

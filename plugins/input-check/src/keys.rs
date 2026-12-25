//! The keyboard that is drawn: the 104 keys of an ANSI board, by the code their switch sends. Windows can tell neither
//! which keys a keyboard has nor how they lie, so it is always this one, and a key that is not on it is named apart.

use std::sync::LazyLock;

/// What a switch sends: its scan code, with `E0` before it for the keys that came after the first PC's.
pub type Code = u16;

pub const ESC: Code = 0x01;
pub const PAUSE: Code = 0x45;
pub const NUM_LOCK: Code = 0xE045;
pub const PRINT_SCREEN: Code = 0xE037;

pub struct Key {
    pub code: Code,
    /// What is on the cap.
    pub cap: &'static str,
    /// Where it is, in widths of a letter key.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The rows: how far down, how far right, and the keys with their cap, their code and their width if it is not one. A gap
/// has no code.
const ROWS: &[(f32, f32, &str)] = &[
    (0., 0., "Esc|1 _ F1|3b F2|3c F3|3d F4|3e _||.5 F5|3f F6|40 F7|41 F8|42 _||.5 F9|43 F10|44 F11|57 F12|58"),
    (0., 15.25, "PrtSc|e037 ScrLk|46 Pause|45"),
    (1.25, 0., "`|29 1|2 2|3 3|4 4|5 5|6 6|7 7|8 8|9 9|a 0|b -|c =|d Backspace|e|2"),
    (1.25, 15.25, "Ins|e052 Home|e047 PgUp|e049"),
    (1.25, 18.5, "Num|e045 /|e035 *|37 −|4a"),
    (2.25, 0., "Tab|f|1.5 Q|10 W|11 E|12 R|13 T|14 Y|15 U|16 I|17 O|18 P|19 [|1a ]|1b \\|2b|1.5"),
    (2.25, 15.25, "Del|e053 End|e04f PgDn|e051"),
    (2.25, 18.5, "7|47 8|48 9|49"),
    (3.25, 0., "Caps|3a|1.75 A|1e S|1f D|20 F|21 G|22 H|23 J|24 K|25 L|26 ;|27 '|28 Enter|1c|2.25"),
    (3.25, 18.5, "4|4b 5|4c 6|4d"),
    (4.25, 0., "Shift|2a|2.25 Z|2c X|2d C|2e V|2f B|30 N|31 M|32 ,|33 .|34 /|35 Shift|36|2.75"),
    (4.25, 16.25, "↑|e048"),
    (4.25, 18.5, "1|4f 2|50 3|51"),
    (5.25, 0., "Ctrl|1d|1.25 Win|e05b|1.25 Alt|38|1.25 |39|6.25 Alt|e038|1.25 Win|e05c|1.25 Menu|e05d|1.25 Ctrl|e01d|1.25"),
    (5.25, 15.25, "←|e04b ↓|e050 →|e04d"),
    (5.25, 18.5, "0|52|2 .|53"),
];

pub static KEYS: LazyLock<Vec<Key>> = LazyLock::new(|| {
    let mut keys = Vec::with_capacity(104);
    for (y, from, row) in ROWS {
        let mut x = *from;
        for key in row.split(' ') {
            let mut parts = key.split('|');
            let cap = parts.next().unwrap_or_default();
            let code = parts.next().unwrap_or_default();
            let w = parts.next().map_or(1., |w| w.parse().unwrap_or(1.));
            if let Ok(code) = Code::from_str_radix(code, 16) {
                let (y, h) = (*y, 1.);
                keys.push(Key {
                    code,
                    cap,
                    x,
                    y,
                    w,
                    h,
                });
            }
            x += w;
        }
    }
    for (cap, code, y) in [("+", 0x4e, 2.25), ("↵", 0xe01c, 4.25)] {
        let (x, w, h) = (21.5, 1., 2.);
        keys.push(Key {
            code,
            cap,
            x,
            y,
            w,
            h,
        });
    }
    keys
});

pub fn on_board(code: Code) -> Option<&'static Key> {
    KEYS.iter().find(|k| k.code == code)
}

/// What to call a key of the board in a sentence, where nobody sees where it is.
pub fn name(code: Code) -> String {
    let side = match code {
        0x1d | 0x2a | 0x38 | 0xe05b => "左 ",
        0xe01d | 0x36 | 0xe038 | 0xe05c => "右 ",
        0x37 | 0x47..=0x53 | 0xe035 | 0xe01c => "小键盘 ",
        0x39 => return "空格".into(),
        _ => "",
    };
    let cap = match code {
        0xe01c => "Enter",
        _ => on_board(code).map_or("", |k| k.cap),
    };
    format!("{side}{cap}")
}

/// The keys that are on some keyboards beside those of the board, by the number Windows has for what they do.
pub fn beside(virtual_key: u16) -> Option<String> {
    let name = match virtual_key {
        0x7c..=0x87 => return Some(format!("F{}", virtual_key - 0x7c + 13)),
        0xad => "静音",
        0xae => "音量 −",
        0xaf => "音量 +",
        0xb0 => "下一首",
        0xb1 => "上一首",
        0xb2 => "停止播放",
        0xb3 => "播放",
        0xa6 => "网页后退",
        0xa7 => "网页前进",
        0xa8 => "刷新",
        0xa9 => "停止",
        0xaa => "搜索",
        0xab => "收藏夹",
        0xac => "主页",
        0xb4 => "邮件",
        0xb5 => "媒体",
        0xb6 => "我的电脑",
        0xb7 => "计算器",
        0x5f => "睡眠",
        0xe2 => "左 Shift 旁边的键",
        _ => return None,
    };
    Some(name.into())
}

/// Which switch it was, from what Windows' hook tells: the scan code, whether `E0` came before it, and the key it takes it
/// for. `None` for what is no key: the Ctrl that Windows makes up before an AltGr, and the noise of a board on which too
/// many are held.
pub fn code_of(scan: u32, extended: bool, virtual_key: u16) -> Option<Code> {
    // These share codes among them, or have another with Ctrl or Alt held.
    match virtual_key {
        0x90 => return Some(NUM_LOCK),
        0x13 | 0x03 => return Some(PAUSE),
        0x2c => return Some(PRINT_SCREEN),
        _ => {}
    }
    if virtual_key >= 0xff || scan == 0 || scan >= 0xff {
        return None;
    }
    let scan = scan as Code;
    // Windows says that the right Shift is extended. It is not.
    Some(match extended && scan != 0x36 {
        true => 0xe000 | scan,
        false => scan,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_board_has_104_keys_that_do_not_overlap() {
        assert_eq!(KEYS.len(), 104);
        for (i, a) in KEYS.iter().enumerate() {
            assert!(a.x + a.w <= 22.5 && a.y + a.h <= 6.25, "{}", a.cap);
            for b in &KEYS[i + 1..] {
                assert_ne!(a.code, b.code, "{} {}", a.cap, b.cap);
                let apart =
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                assert!(apart, "{} {}", a.cap, b.cap);
            }
        }
        assert_eq!(on_board(0xe01d).unwrap().x, 13.75);
    }

    #[test]
    fn keys_are_told_apart() {
        assert_eq!(code_of(0x1c, true, 0x0d), Some(0xe01c));
        assert_eq!(code_of(0x1c, false, 0x0d), Some(0x1c));
        // Num Lock and Pause send one code.
        assert_eq!(code_of(0x45, true, 0x90), Some(NUM_LOCK));
        assert_eq!(code_of(0x45, false, 0x13), Some(PAUSE));
        assert_eq!(code_of(0x46, true, 0x03), Some(PAUSE));
        // With Alt.
        assert_eq!(code_of(0x54, false, 0x2c), Some(PRINT_SCREEN));
        assert_eq!(code_of(0x36, true, 0xa1), Some(0x36));
        // AltGr's Ctrl, and a board that gave up.
        assert_eq!(code_of(0x21d, false, 0xa2), None);
        assert_eq!(code_of(0xff, false, 0xff), None);
    }

    #[test]
    fn keys_have_names() {
        assert_eq!(name(0x12), "E");
        assert_eq!(name(0x36), "右 Shift");
        assert_eq!(name(0x4e), "小键盘 +");
        assert_eq!(name(0xe01c), "小键盘 Enter");
        assert_eq!(name(0x39), "空格");
        assert_eq!(beside(0xaf).as_deref(), Some("音量 +"));
        assert_eq!(beside(0x7c).as_deref(), Some("F13"));
        assert_eq!(beside(0x41), None);
        for key in KEYS.iter() {
            assert!(!name(key.code).trim().is_empty());
        }
    }
}

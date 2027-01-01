//! mGBA as a library: one game that runs a frame at a time, as fast as it is asked to. It opens no file and no window, plays no
//! sound and starts no thread; all of that is for whoever has it. What is mGBA's, and under which license, is in `UPSTREAM.md`.
#![cfg(all(windows, target_env = "msvc"))]

use std::ffi::c_void;
use std::sync::Once;

/// The buttons of the game, as bits of what [`Game::frame`] is told is down.
pub mod button {
    pub const A: u16 = 1;
    pub const B: u16 = 1 << 1;
    pub const SELECT: u16 = 1 << 2;
    pub const START: u16 = 1 << 3;
    pub const RIGHT: u16 = 1 << 4;
    pub const LEFT: u16 = 1 << 5;
    pub const UP: u16 = 1 << 6;
    pub const DOWN: u16 = 1 << 7;
    /// The two on the shoulders. Only a GBA has them.
    pub const R: u16 = 1 << 8;
    pub const L: u16 = 1 << 9;
}

/// Frames a second, of the picture: the same for all three.
pub const RATE: f64 = 16_777_216. / 280_896.;
/// No cartridge is larger.
pub const LARGEST: usize = 32 << 20;

/// How long a row of [`Game::pixels`] is. A GB with a border around its picture would need all of it.
const STRIDE: usize = 256;
const ROWS: usize = 224;
/// How much sound mGBA keeps for whoever takes it late. At the highest rate a picture of a GBA has 4,400 samples.
const KEPT: usize = 0x4000;

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

#[repr(C)]
struct RawCable {
    _private: [u8; 0],
}

#[repr(C)]
struct RawClock {
    computer: i64,
    ahead: i64,
    late: i64,
}

extern "C" {
    fn game_setup();
    fn game_open(
        rom: *const u8,
        size: usize,
        save: *const u8,
        saved: usize,
        pixels: *mut u32,
        stride: usize,
        frames: usize,
    ) -> *mut Raw;
    fn game_end(game: *mut Raw);
    fn game_close(game: *mut Raw);
    fn game_frame(game: *mut Raw, keys: u32);
    fn game_size(game: *mut Raw, width: *mut u32, height: *mut u32);
    fn game_is_gba(game: *mut Raw) -> i32;
    fn game_rate(game: *mut Raw) -> u32;
    fn game_sound(game: *mut Raw, to: *mut [i16; 2], frames: usize) -> usize;
    fn game_saved(game: *mut Raw, to: *mut u8, room: usize) -> usize;
    fn game_moment(
        game: *mut Raw,
        give: extern "C" fn(*mut c_void, *const u8, usize),
        context: *mut c_void,
    ) -> i32;
    fn game_go_to(game: *mut Raw, moment: *const u8, size: usize, with_save: i32) -> i32;
    fn game_late(game: *mut Raw) -> i64;
    fn cable_open(first: *mut Raw, second: *mut Raw, clocks: *const RawClock) -> *mut RawCable;
    fn cable_close(cable: *mut RawCable);
    fn cable_frame(cable: *mut RawCable, first: u32, second: u32) -> i32;
    fn cable_mark(cable: *mut RawCable) -> u64;
}

/// A game that is in its console, switched on.
pub struct Game {
    raw: *mut Raw,
    pixels: Box<[u32]>,
    /// mGBA reads from it for as long as the game runs.
    _rom: Box<[u8]>,
}

// What takes `&self` and changes something in mGBA leaves the picture alone, which is all that is lent out, and a game is at one
// thread at a time: it is not `Sync`.
//
// SAFETY: mGBA keeps what is a game's with the game, and what all of them share is only read once it is set up. Nothing in it
// asks which thread it is on.
unsafe impl Send for Game {}

impl Game {
    /// Switches on the game in `rom`, with what it had `saved` before (empty when it never did). None when `rom` is no game
    /// for any of the three.
    pub fn open(rom: Vec<u8>, saved: &[u8]) -> Option<Game> {
        static SETUP: Once = Once::new();
        // SAFETY: once, before there is a game.
        SETUP.call_once(|| unsafe { game_setup() });
        if rom.is_empty() || rom.len() > LARGEST {
            return None;
        }
        let rom = rom.into_boxed_slice();
        let mut pixels = vec![0; STRIDE * ROWS].into_boxed_slice();
        // SAFETY: both boxes stay where they are for as long as the game, and `saved` is copied.
        let raw = unsafe {
            game_open(
                rom.as_ptr(),
                rom.len(),
                saved.as_ptr(),
                saved.len(),
                pixels.as_mut_ptr(),
                STRIDE,
                KEPT,
            )
        };
        (!raw.is_null()).then(|| Game {
            raw,
            pixels,
            _rom: rom,
        })
    }

    /// Goes on by one picture, with the buttons in `down` held ([`button`]).
    pub fn frame(&mut self, down: u16) {
        // SAFETY: the game lives, and nothing else has it.
        unsafe { game_frame(self.raw, u32::from(down & 0x3ff)) }
    }

    /// How wide and high the picture is.
    pub fn size(&self) -> (usize, usize) {
        let (mut width, mut height) = (0, 0);
        // SAFETY: only asks; both outlive the call.
        unsafe { game_size(self.raw, &mut width, &mut height) };
        ((width as usize).min(STRIDE), (height as usize).min(ROWS))
    }

    /// The rows of the picture from the top, each pixel as red, green and blue from the lowest byte up. The highest means nothing.
    pub fn rows(&self) -> impl Iterator<Item = &[u32]> {
        let (width, height) = self.size();
        self.pixels
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .take(height)
            .map(move |row| &row[..width])
    }

    /// Whether it is a game for the GBA. The other two are one console here.
    pub fn is_gba(&self) -> bool {
        // SAFETY: only asks.
        unsafe { game_is_gba(self.raw) != 0 }
    }

    /// How many seconds the clock of the cartridge is behind this computer's, by what came with the save. Another computer finds
    /// something else when it is in another time zone. Never more than [`LATEST`]: a save that says so is broken, and its clock
    /// goes by the computer's.
    pub fn late(&self) -> i64 {
        // SAFETY: only asks.
        let late = unsafe { game_late(self.raw) };
        match late.unsigned_abs() > LATEST as u64 {
            true => 0,
            false => late,
        }
    }

    /// How many samples of sound a second has now. A game for the GBA sets it, mostly as it begins: ask after each picture.
    pub fn sound_rate(&self) -> u32 {
        // SAFETY: only asks.
        unsafe { game_rate(self.raw) }
    }

    /// Adds the sound since it was last taken to `to`, left and right.
    pub fn take_sound(&self, to: &mut Vec<[i16; 2]>) {
        let before = to.len();
        to.resize(before + KEPT, [0; 2]);
        // SAFETY: there is room for as much as is asked for.
        let count = unsafe { game_sound(self.raw, to[before..].as_mut_ptr(), KEPT) };
        to.truncate(before + count.min(KEPT));
    }

    /// What the game has saved until now, the same as the `.sav` of other emulators. Empty when it never saved.
    pub fn saved(&self) -> Vec<u8> {
        // SAFETY: it writes only when there is as much room as it says it needs.
        unsafe {
            let size = game_saved(self.raw, std::ptr::null_mut(), 0);
            let mut all = vec![0; size];
            game_saved(self.raw, all.as_mut_ptr(), size);
            all
        }
    }

    /// Everything as it is now, to go back to. Good for this game in this version of mGBA and in later ones.
    pub fn moment(&self) -> Option<Vec<u8>> {
        extern "C" fn give(to: *mut c_void, all: *const u8, size: usize) {
            // SAFETY: `to` is the vector below, which waits, and mGBA has `size` bytes there.
            unsafe { (*to.cast::<Vec<u8>>()).extend(std::slice::from_raw_parts(all, size)) }
        }
        let mut all = Vec::new();
        // SAFETY: `all` is written during the call alone.
        let ok = unsafe { game_moment(self.raw, give, (&raw mut all).cast()) };
        (ok != 0 && !all.is_empty()).then_some(all)
    }

    /// Goes to a moment of [`Game::moment`]. False, with nothing changed, when it is not one of this game. `with_save`: what the game had saved then is what it has saved, as after going back by some seconds. Without it
    /// what it saved since stays, until the game itself saves again.
    #[must_use]
    pub fn go_to(&mut self, moment: &[u8], with_save: bool) -> bool {
        // SAFETY: read during the call alone.
        unsafe { game_go_to(self.raw, moment.as_ptr(), moment.len(), with_save.into()) != 0 }
    }

    /// Switches it off. What it has saved in the end, with the clock of the cartridge if it has one.
    pub fn end(self) -> Vec<u8> {
        // SAFETY: nothing runs the game after this; `saved` reads what is ours.
        unsafe { game_end(self.raw) };
        self.saved()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        // SAFETY: made by `game_open`, and gone after this.
        unsafe { game_close(self.raw) }
    }
}

/// How many seconds the clock of a cartridge can be away from a computer's, before or behind: it has no more than a hundred years.
pub const LATEST: i64 = 100 * 366 * 86_400;

/// The clock of a cartridge as a pair begins. It goes on with the pictures.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    /// What it says, as milliseconds since 1970 where this computer is.
    pub says: i64,
    /// How many seconds the wall is ahead of that. It stays so, also when an hour is left out here and not where the other is.
    pub ahead: i64,
    /// [`Game::late`] on the computer that the save is from, so that it is the same after this.
    pub late: i64,
}

/// Two games for the GBA in two consoles with a cable between them. With the same games, saves, clock and buttons it goes the same
/// way on every computer, so each of two people has both, and only the buttons travel.
pub struct Pair {
    cable: *mut RawCable,
    games: [Game; 2],
}

// SAFETY: as for `Game`; the cable is this pair's alone.
unsafe impl Send for Pair {}

impl Pair {
    /// Puts the cable in and switches both on. The first is the one that leads on the cable. None when one of them is not for the
    /// GBA.
    pub fn new(games: [Game; 2], clocks: [Clock; 2]) -> Option<Pair> {
        if !games.iter().all(Game::is_gba) {
            return None;
        }
        let clocks = clocks.map(|c| RawClock {
            computer: c.says.wrapping_add(c.late.wrapping_mul(1000)),
            ahead: c.ahead,
            late: c.late,
        });
        // SAFETY: both live as long as the cable: `Drop` and `part` take that out first. The clocks are read during the call.
        let cable = unsafe { cable_open(games[0].raw, games[1].raw, clocks.as_ptr()) };
        // Only then: one without a cable is not to be dropped.
        (!cable.is_null()).then(|| Pair { cable, games })
    }

    /// Goes on by one picture of both, with these buttons held. False when they wait for each other for ever.
    #[must_use]
    pub fn frame(&mut self, down: [u16; 2]) -> bool {
        let [first, second] = down.map(|d| u32::from(d & 0x3ff));
        // SAFETY: the cable and both games live.
        unsafe { cable_frame(self.cable, first, second) != 0 }
    }

    /// To look at, to hear, and to keep. It is not to be had as its own, which could be taken out while the cable is in.
    pub fn peek(&self, which: usize) -> &Game {
        &self.games[which]
    }

    /// Takes the cable out and switches the other one off. The one that is left goes on by itself.
    pub fn part(self, which: usize) -> Game {
        let pair = std::mem::ManuallyDrop::new(self);
        // SAFETY: the cable goes first, and both games are taken out once, as `pair` is never dropped.
        let [first, second] = unsafe {
            cable_close(pair.cable);
            std::ptr::read(&pair.games)
        };
        if which == 0 {
            first
        } else {
            second
        }
    }

    /// A number for everything in the memory of both: another one means that they went another way.
    pub fn mark(&mut self) -> u64 {
        // SAFETY: only reads what is the games'.
        unsafe { cable_mark(self.cable) }
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        // SAFETY: the games are dropped after this.
        unsafe { cable_close(self.cable) }
    }
}

#[cfg(test)]
mod tests;

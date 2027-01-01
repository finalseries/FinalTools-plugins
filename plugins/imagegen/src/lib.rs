//! AI pictures, the plug-in: its own window with a canvas, where a sentence becomes a picture and a picture the next one.
//! A service draws them: OpenAI's, on the person's ChatGPT subscription or with their own API key, or Google's Nano Banana
//! with their own Gemini key. Each picture is a request of its own, so one that fails leaves the others alone, and each is
//! saved in the Downloads folder as it comes, with its prompt written into the file.
//!
//! The parts that speak to the services, name the files and write the prompt into them are ported from ima2-gen; each
//! of those modules says so.

#![deny(unsafe_code)]

mod api;
mod base64;
mod before;
pub mod canvas;
mod chatgpt;
#[allow(unsafe_code)]
mod codex;
mod name;
mod picture;
#[allow(unsafe_code)]
mod wallet;

/// Pictures being made at once.
const MAX_AT_ONCE: usize = 8;
/// Reference pictures sent with a prompt.
const MAX_REFERENCES: usize = 4;
/// One reference picture; as a data URL it stays under OpenAI's 20 MiB.
const MAX_REFERENCE_BYTES: u64 = 15_000_000;
const TOO_LARGE: lang::Text = lang::Text::new(
    "太大了，一张参考图最多 15 MB",
    "Too large. A reference image can be up to 15 MB.",
);
/// All of them together.
const MAX_REFERENCES_BYTES: usize = 20_000_000;
/// And for Gemini, whose whole request is 20 MB at most, with the pictures in base64.
const MAX_GEMINI_BYTES: usize = 14_000_000;

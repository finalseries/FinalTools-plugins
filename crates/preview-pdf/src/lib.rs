//! PDF files in a preview. In the process that reads (`safe_read::worker`) [`Pdf`] finds the pages of a file and has Windows
//! draw what is asked for of them ([`part`]). In the one with the windows [`body`] asks for what is seen, and shows it.
//!
//! Windows' renderer cannot read every file: not those with the newest encryption, those of which one page is broken, those
//! that were cut off, or those over 2 GB. So this crate reads the structure of a file itself, and has the renderer see one page
//! at a time as a file of its own (`single`). Of a file no more is read than what is needed for that.
//!
//! Nothing that a file wants done is done: what acts by itself never gets to Windows, and nothing is connected to.

#![cfg(windows)]
#![deny(unsafe_code)]

pub mod body;
mod check;
#[allow(unsafe_code)]
mod cng;
mod crypt;
#[allow(unsafe_code)]
mod engine;
mod file;
mod filter;
mod held;
mod object;
mod pages;
pub mod part;
mod place;
mod show;
mod single;
mod thumbs;

pub use show::Pdf;

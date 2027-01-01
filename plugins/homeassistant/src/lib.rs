//! Home Assistant, a FinalTools plug-in: the devices of the person's own Home Assistant, to look at and to use.
//!
//! What is typed in FinalTools finds a device, and Enter turns it on or off. All of it is one window that stands in FinalTools'
//! panel ([`window`]); a FinalTools from before it had a place for one gets the same things as a list of its own components
//! ([`panel`]). When it is closed nothing runs.
//!
//! A thread ([`link`]) speaks with that one Home Assistant ([`socket`]) and nobody else, as the person who signed in ([`login`]).

#![cfg(windows)]
#![deny(unsafe_code)]

// The Home Assistant of the tests is shared with `tests/host.rs`, which knows this crate by its name.
#[cfg(test)]
extern crate self as homeassistant;
#[cfg(test)]
#[path = "../tests/house/mod.rs"]
mod house;

pub mod address;
mod app;
pub mod home;
pub mod http;
mod icons;
pub mod kept;
pub mod link;
pub mod login;
#[path = "../../../shared/mail.rs"]
mod mail;
pub mod net;
pub mod page;
pub mod panel;
mod plugin;
pub mod sign_in;
pub mod socket;
mod tls;
mod token;
#[allow(unsafe_code)]
pub mod win;
pub mod window;

pub use app::run;

/// Bytes nobody can guess.
pub fn random<const N: usize>() -> [u8; N] {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut out = [0; N];
    SystemRandom::new()
        .fill(&mut out)
        .expect("Windows gives random numbers");
    out
}

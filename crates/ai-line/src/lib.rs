//! Claude, ChatGPT, Grok and Gemini, for a plug-in that has one of them write something: by the command-line program of its
//! maker that is signed in on this computer ([`cli`]), or by its API with the person's own key ([`api`], which the host sends).
//! Who they are is in [`who`]. What is asked and what is made of it is the plug-in's.

#![deny(unsafe_code)]

pub mod api;
pub mod cli;
pub mod who;

#[cfg(windows)]
#[allow(unsafe_code)]
mod win;

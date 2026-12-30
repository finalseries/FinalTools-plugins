//! The canvas: boxes that are linked, each a picture, words or a drawing made of what goes into it. It is a window of its own,
//! in a process of its own, for the panel's ends with the panel.

pub mod app;
#[allow(unsafe_code)]
mod book;
mod desk;
mod graph;
mod icons;
mod layout;
#[allow(unsafe_code)]
mod library;
#[path = "../../../../shared/mail.rs"]
mod mail;
#[allow(unsafe_code)]
mod net;
mod paint;
mod queue;
#[allow(unsafe_code)]
#[path = "../../../../shared/recycle.rs"]
mod recycle;
mod rewrite;
#[allow(dead_code)]
mod theme;
mod work;

//! The canvas: boxes that are linked, each a picture, words or a drawing made of what goes into it. It is the
//! plug-in's window.

#[allow(unsafe_code)]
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
mod page;
mod paint;
mod queue;
#[allow(unsafe_code)]
#[path = "../../../../shared/recycle.rs"]
mod recycle;
mod rewrite;
mod sign_in;
#[allow(dead_code)]
mod theme;
mod work;

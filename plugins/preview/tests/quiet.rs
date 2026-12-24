//! One test alone: how a panic is reported is the whole process's.
#![cfg(windows)]

use std::sync::atomic::{AtomicBool, Ordering};

/// `ft_plugin_guest::run` sets a hook that writes the panic's message to `crash.txt`, and makes the plug-in next.
#[test]
fn a_panic_leaves_no_word_behind() {
    static WRITTEN: AtomicBool = AtomicBool::new(false);
    std::panic::set_hook(Box::new(|_| WRITTEN.store(true, Ordering::Relaxed)));
    let _plugin = preview::Preview::default();
    let ended = std::panic::catch_unwind(|| panic!("private.png"));
    assert!(ended.is_err() && !WRITTEN.load(Ordering::Relaxed));
}

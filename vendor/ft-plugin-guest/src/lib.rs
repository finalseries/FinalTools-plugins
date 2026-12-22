//! The plug-in side of the ABI (`docs/08-plugins/design.md`, section 6). A plug-in is a core WebAssembly module for
//! `wasm32-unknown-unknown`, no WASI, that exports:
//!
//! - `memory`: its linear memory;
//! - `ft_api() -> i32`: the host API it was built against ([`ft_plugin_core::API`]);
//! - `ft_alloc(len: i32) -> i32`: a place for the host to write the next frame of `len` bytes; good until `ft_handle`;
//! - `ft_handle(ptr: i32, len: i32)`: handle the frame the host wrote at the place `ft_alloc` gave.
//!
//! and imports, from the module `finaltools`:
//!
//! - `ft_send(ptr: i32, len: i32)`: one frame for the host, read before the call returns.
//!
//! Every frame is [`ft_plugin_core::wire`]'s. The host writes a `ToPlugin` frame into the plug-in's memory and calls
//! `ft_handle`; while it runs the plug-in calls `ft_send` for each `FromPlugin` frame it has, in the order the host is
//! to act on them, and returns. Nothing happens between calls: a plug-in has no thread, no timer and no entry but
//! `ft_handle`. A trap, a frame the host cannot read, or a message that fails `FromPlugin::check` stops the plug-in.
//!
//! A plug-in implements [`Plugin`] and names the type with [`plugin!`], which writes the exports around one instance
//! of it. On a target other than `wasm32`, `ft_send` goes to a thread-local outbox instead ([`sent`]), so a plug-in's
//! logic can be tested natively with [`deliver`].

use std::cell::RefCell;

use ft_plugin_core::protocol::{FileId, FromPlugin, Level, RequestId, ToPlugin};
use ft_plugin_core::ui::Tree;
use ft_plugin_core::wire;

pub use ft_plugin_core as core;

/// What a plug-in does with each message. One instance lives from `Open` to `Close`.
pub trait Plugin: Default {
    /// `payload` is the frame's payload: the record with an `Open` that has one, a file's bytes after a `Read`, an HTTP
    /// body after an `Http`, empty otherwise.
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host);
}

/// The plug-in's way back to the host: every method sends one frame.
#[derive(Debug, Default)]
pub struct Host {
    _private: (),
}

impl Host {
    pub fn send(&mut self, message: &FromPlugin, payload: &[u8]) {
        send_frame(&wire::encode(message, payload));
    }

    /// The whole interface, replacing the one before.
    pub fn ui(&mut self, tree: Tree) {
        self.send(&FromPlugin::Ui { tree }, &[]);
    }

    pub fn notify(&mut self, text: &str, level: Level) {
        self.send(&FromPlugin::Notify { text: text.to_string(), level }, &[]);
    }

    /// 打开所在文件夹 for a file this plug-in wrote, by the number `Written` gave. Only while handling an event, once
    /// per message: the host stops a plug-in that sends it otherwise.
    pub fn reveal(&mut self, file: FileId) {
        self.send(&FromPlugin::Reveal { file }, &[]);
    }

    /// Keeps `record` for this plug-in's next `Open`, replacing the one before; empty forgets it. Only when `Open`
    /// carried `record`: a host without it does not know the message and stops the plug-in.
    pub fn save(&mut self, request: RequestId, record: &[u8]) {
        self.send(&FromPlugin::Save { request }, record);
    }

    pub fn close(&mut self) {
        self.send(&FromPlugin::Close, &[]);
    }
}

thread_local! {
    /// The buffer `ft_alloc` made for the next frame; `ft_handle` takes it.
    static INBOX: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    /// Off `wasm32`: the frames sent, for tests.
    static OUTBOX: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

#[cfg(target_arch = "wasm32")]
mod imports {
    #[link(wasm_import_module = "finaltools")]
    extern "C" {
        pub fn ft_send(ptr: i32, len: i32);
    }
}

#[cfg(target_arch = "wasm32")]
fn send_frame(frame: &[u8]) {
    // SAFETY: the host reads `len` bytes at `ptr` from this module's memory before the call returns and keeps no
    // reference to them; the slice is alive for the whole call.
    unsafe { imports::ft_send(frame.as_ptr() as i32, frame.len() as i32) }
}

#[cfg(not(target_arch = "wasm32"))]
fn send_frame(frame: &[u8]) {
    OUTBOX.with(|o| o.borrow_mut().push(frame.to_vec()));
}

/// Off `wasm32`: the frames sent since the last call, decoded, in order. Panics on a frame the host would refuse.
#[cfg(not(target_arch = "wasm32"))]
pub fn sent() -> Vec<(FromPlugin, Vec<u8>)> {
    OUTBOX.with(|o| {
        o.borrow_mut()
            .drain(..)
            .map(|f| {
                let (m, p) = wire::from_plugin(&f).expect("a frame the host can read");
                (m, p.to_vec())
            })
            .collect()
    })
}

/// Off `wasm32`: one message to a plug-in, as the host would deliver it; the answers are in [`sent`].
#[cfg(not(target_arch = "wasm32"))]
pub fn deliver<P: Plugin>(plugin: &mut P, message: ToPlugin, payload: &[u8]) {
    plugin.handle(message, payload, &mut Host::default());
}

/// The export `ft_alloc`: a buffer of `len` bytes for the host's next frame.
#[doc(hidden)]
pub fn alloc(len: i32) -> i32 {
    let mut buffer = vec![0u8; usize::try_from(len).unwrap_or(0)];
    let ptr = buffer.as_mut_ptr() as usize as i32;
    INBOX.with(|b| *b.borrow_mut() = Some(buffer));
    ptr
}

/// The export `ft_handle`: the frame at the buffer `ft_alloc` gave, handled by `plugin`.
#[doc(hidden)]
pub fn handle<P: Plugin>(plugin: &mut P, ptr: i32, len: i32) {
    let Some(buffer) = INBOX.with(|b| b.borrow_mut().take()) else { return };
    if buffer.as_ptr() as usize as i32 != ptr || buffer.len() != usize::try_from(len).unwrap_or(usize::MAX) {
        return;
    }
    let Ok((message, payload)) = wire::decode::<ToPlugin>(&buffer) else { return };
    plugin.handle(message, payload, &mut Host::default());
}

/// Writes the module's exports around one instance of `$plugin`.
///
/// ```ignore
/// #[derive(Default)]
/// struct Echo { /* ... */ }
/// impl ft_plugin_guest::Plugin for Echo { /* ... */ }
/// ft_plugin_guest::plugin!(Echo);
/// ```
#[macro_export]
macro_rules! plugin {
    ($plugin:ty) => {
        thread_local! {
            static FT_PLUGIN: ::std::cell::RefCell<$plugin> = ::std::cell::RefCell::new(<$plugin as ::std::default::Default>::default());
        }

        #[no_mangle]
        pub extern "C" fn ft_api() -> i32 {
            $crate::core::API as i32
        }

        #[no_mangle]
        pub extern "C" fn ft_alloc(len: i32) -> i32 {
            $crate::alloc(len)
        }

        #[no_mangle]
        pub extern "C" fn ft_handle(ptr: i32, len: i32) {
            FT_PLUGIN.with(|p| $crate::handle(&mut *p.borrow_mut(), ptr, len));
        }
    };
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use ft_plugin_core::ui::{Kind, Node};

    #[derive(Default)]
    struct Counter {
        seen: u32,
    }

    impl Plugin for Counter {
        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
            self.seen += 1;
            if let ToPlugin::Close = message {
                host.close();
            } else {
                host.ui(Tree { root: Node { id: format!("n{}-{}", self.seen, payload.len()), kind: Kind::Divider } });
            }
        }
    }

    #[test]
    fn the_exports_take_a_frame_through_the_inbox_and_the_answers_come_out_of_the_outbox() {
        let mut plugin = Counter::default();
        let frame = wire::to_plugin(&ToPlugin::Open { api: ft_plugin_core::API, record: None }, b"xyz");
        let ptr = alloc(frame.len() as i32);
        INBOX.with(|b| b.borrow_mut().as_mut().unwrap().copy_from_slice(&frame));
        handle(&mut plugin, ptr, frame.len() as i32);
        let out = sent();
        assert_eq!(out.len(), 1);
        assert!(matches!(&out[0].0, FromPlugin::Ui { tree } if tree.root.id == "n1-3"));
        assert_eq!(plugin.seen, 1);
    }

    #[test]
    fn a_handle_without_a_matching_alloc_does_nothing() {
        let mut plugin = Counter::default();
        handle(&mut plugin, 16, 4);
        let ptr = alloc(8);
        handle(&mut plugin, ptr + 1, 8);
        assert_eq!(plugin.seen, 0);
        assert!(sent().is_empty());
        let ptr = alloc(2);
        handle(&mut plugin, ptr, 2);
        assert_eq!(plugin.seen, 0, "a frame too short to read is dropped");
    }

    #[test]
    fn deliver_is_the_native_shortcut() {
        let mut plugin = Counter::default();
        deliver(&mut plugin, ToPlugin::Input { text: "hi".into() }, &[]);
        deliver(&mut plugin, ToPlugin::Close, &[]);
        let out = sent();
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].0, FromPlugin::Close);
    }
}

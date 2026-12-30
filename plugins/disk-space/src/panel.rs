//! The panel.

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin};

#[derive(Default)]
pub struct DiskSpace {}

impl Plugin for DiskSpace {
    fn handle(&mut self, _message: ToPlugin, _payload: &[u8], _host: &mut Host) {}
}

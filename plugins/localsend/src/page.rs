//! The plug-in's page in FinalTools: whether this device takes files, as whom and to where, and who need not ask. What it says
//! is what is kept, and [`Hub::set`] does what is set.

use std::sync::Arc;

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Group, Kind, Page, Value};

use crate::hub::{Hub, State};
use crate::proto::clean;
use crate::scene::Act;
use crate::settings::{folder, Trusted, MAX_ALIAS};
use crate::win;

/// Far more than anybody has; the page takes no more than 500 rows.
const MOST: usize = 400;

/// The row of a device that need not ask.
fn row(of: &Trusted) -> String {
    let print: String = of.fingerprint.chars().take(32).collect();
    format!("forget.{}", print.to_lowercase())
}

pub fn page(state: &State) -> Page {
    let s = &state.settings;
    // Before the first use nothing is taken, whatever is set.
    let on = s.receive && state.used;
    let about = match on {
        true if state.deaf => "没有打开网络端口，现在收不到。关掉再打开试试",
        true => "面板关着也能收，收之前会先问你",
        false => "别的设备现在找不到这台电脑，打开面板时除外",
    };
    let place = folder(s).to_string_lossy().into_owned();
    let label = if state.placing {
        "正在选择"
    } else {
        "更改"
    };
    let change = Kind::Button {
        label: label.into(),
        danger: false,
        busy: state.placing,
        confirm: None,
    };
    let mut own = Group::new()
        .toggle("receive", "接收文件和文字", on)
        .detail(about)
        .text("name", "名称", &s.alias, "")
        .detail("别的设备上看到的名称")
        .row("place", "保存到", change)
        .detail(&clean(&place, 300))
        .enabled(on);
    if s.folder.is_some() {
        own = own.button("usual", "改回「下载」文件夹").enabled(on);
    }
    let trusted: Vec<_> = s.trusted.iter().take(MOST).collect();
    let says = "收文件时勾选「以后自动接收此设备的文件」，那台设备就会列在这里。它发来的文件直接保存，不再询问。";
    let friends = match trusted.len() {
        0 => Group::new().row(
            "trusted",
            "自动接收的设备",
            Kind::Info {
                value: "还没有".into(),
                level: Level::Info,
            },
        ),
        n => Group::new().link("trusted", "自动接收的设备", "trusted", &format!("{n} 台")),
    };
    let page = Page::new().group(own).group(friends.note(says));
    if trusted.is_empty() {
        return page;
    }
    let all = trusted.into_iter().fold(Group::new(), |group, friend| {
        let name = clean(&friend.alias, MAX_ALIAS);
        let name = if name.is_empty() {
            "未命名".into()
        } else {
            name
        };
        let kind = Kind::Button {
            label: "移除".into(),
            danger: false,
            busy: false,
            confirm: None,
        };
        group.row(&row(friend), &name, kind)
    });
    let all = all.note("移除后，它再发来文件时会先问你。");
    page.page("trusted", "自动接收的设备", vec![all])
}

impl Hub {
    /// The person set a row. Why it did not come about, if it did not.
    pub fn set(self: &Arc<Hub>, id: &str, value: &Value) -> Result<(), String> {
        let first = !self.state().used;
        if first && id != "receive" {
            // It said that nothing is taken, and goes on so.
            self.state().settings.receive = false;
        }
        match (id, value) {
            ("receive", Value::On(on)) => self.act(Act::Receive(*on)),
            ("name", Value::Text(name)) => self.act(Act::Name(name.clone())),
            ("usual", _) => self.act(Act::Folder(None)),
            ("place", _) => {
                self.choose_place();
                return Ok(());
            }
            (id, _) => {
                let there = self.state().settings.trusted.clone();
                if let Some(friend) = there.into_iter().find(|t| row(t) == id) {
                    self.act(Act::Forget(friend.fingerprint));
                }
            }
        }
        match self.state().unsaved {
            true => Err("没有保存下来，重新启动后会恢复原状。请看看磁盘是不是满了".into()),
            false => Ok(()),
        }
    }

    /// Asks for the folder over FinalTools' window, which waits for it.
    fn choose_place(self: &Arc<Hub>) {
        if self.change(|state| std::mem::replace(&mut state.placing, true)) {
            return;
        }
        let owner = win::foremost();
        let hub = self.clone();
        std::thread::spawn(move || {
            let chosen = win::choose(owner, true, false, &win::Choice::default());
            let place = chosen.and_then(|mut paths| paths.pop());
            hub.change(|state| state.placing = false);
            if place.is_some() {
                hub.act(Act::Folder(place));
            }
        });
    }
}

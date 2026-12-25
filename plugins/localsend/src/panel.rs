//! The panel in FinalTools: a short list. What is typed goes to a device with Enter; for everything else there is the window.

use std::sync::Arc;

use ft_plugin_guest::core::ui::{Action, Event, Kind, ListRow, Node, TextStyle, Tree};

use crate::hub::{Cargo, Hub, State};
use crate::proto::clean;
use crate::scene::{Peer, PeerState};

/// Devices in the list. The window has all of them.
pub const ROWS: usize = 8;
/// Characters of a name in a button.
const NAME: usize = 24;

/// What only matters while the panel is open.
#[derive(Debug, Default)]
pub struct View {
    /// The input box.
    pub typed: String,
    /// Counts what was typed: what was sent of an earlier text says nothing of this one.
    pub batch: u64,
    pub note: Option<String>,
}

fn node(id: &str, kind: Kind) -> Node {
    let id = id.into();
    Node { id, kind }
}

fn words(id: &str, text: impl Into<String>, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

/// How it goes with a device, in a few words.
fn state(peer: &Peer) -> String {
    match &peer.state {
        PeerState::Idle => String::new(),
        PeerState::Waiting(_) => "等待接收…".into(),
        PeerState::Moving { part, .. } => format!("{:.0}%", (part * 100.).floor()),
        PeerState::Pin { .. } => "需要 PIN".into(),
        PeerState::Done => "已发送".into(),
        PeerState::Failed { short, .. } => short.clone(),
    }
}

pub fn draw(known: &State) -> Tree {
    let view = &known.view;
    let typed = !view.typed.trim().is_empty();
    let peers: Vec<Peer> = known.peers(view.batch).into_iter().take(ROWS).collect();
    let mut all = Vec::new();
    if known.deaf {
        let text = "没有打开网络端口，现在不能收发。请关掉面板再打开一次。";
        all.push(words("deaf", text, TextStyle::Body));
    }
    if let Some(note) = &view.note {
        all.push(words("note", note, TextStyle::Body));
    }
    let mut rows: Vec<ListRow> = Vec::new();
    let open = ListRow {
        id: "window".into(),
        icon: None,
        title: "打开互传窗口".into(),
        subtitle: "拖文件、看进度、设置".into(),
        right: "Ctrl+O".into(),
        buttons: Vec::new(),
    };
    let of = |peer: &Peer| {
        let model = (!peer.model.is_empty()).then_some(peer.model.as_str());
        let about = [(!peer.secure).then_some("未加密"), model];
        let about: Vec<&str> = about.into_iter().flatten().collect();
        ListRow {
            id: format!("d{}", peer.id),
            icon: None,
            title: match typed {
                true => format!("发给「{}」", peer.name),
                false => peer.name.clone(),
            },
            subtitle: about.join(" · "),
            right: state(peer),
            buttons: Vec::new(),
        }
    };
    if !typed {
        rows.push(open.clone());
    }
    rows.extend(peers.iter().map(of));
    if typed {
        rows.push(open);
    }
    all.push(node("rows", Kind::List { rows }));
    if peers.is_empty() {
        let text = match known.looking() {
            true => "正在寻找附近的设备……",
            false => "附近没有设备。请在同一网络的设备上打开 LocalSend。",
        };
        all.push(words("none", text, TextStyle::Hint));
    } else if !typed {
        let text = "直接打字，按 Enter 就能把文字发过去。";
        all.push(words("hint", text, TextStyle::Hint));
    }
    let action = |id: String, label: String, shortcut: &str| Action {
        id,
        label,
        shortcut: shortcut.into(),
        enabled: true,
        danger: false,
    };
    let mut actions = vec![action("window".into(), "打开互传窗口".into(), "ctrl+o")];
    if typed {
        // The first is what Enter does.
        let to = peers.iter().map(|p| {
            let label = format!("发给「{}」", clean(&p.name, NAME));
            action(format!("d{}", p.id), label, "")
        });
        actions.splice(0..0, to);
    }
    all.push(node("actions", Kind::Actions { actions }));
    let root = node("root", Kind::Column { children: all });
    Tree { root }
}

impl Hub {
    pub fn typed(&self, text: String) {
        let mut state = self.state();
        state.view.typed = text;
        state.view.batch = state.number();
        state.draw();
    }

    pub fn event(self: &Arc<Hub>, event: Event) {
        self.state().view.note = None;
        match event {
            Event::RowClicked { row: id, .. } | Event::Acted { action: id, .. } => self.chosen(&id),
            _ => {}
        }
        self.state().draw();
    }

    fn chosen(self: &Arc<Hub>, id: &str) {
        let device = id.strip_prefix('d').and_then(|id| id.parse::<u64>().ok());
        let Some(device) = device else {
            return self.open_window();
        };
        let (typed, batch, now) = {
            let state = self.state();
            let now = state.peers(state.view.batch);
            let now = now.into_iter().find(|p| p.id == device).map(|p| p.state);
            (state.view.typed.clone(), state.view.batch, now)
        };
        match now {
            // It is on its way or there, and Enter was pressed once more.
            Some(PeerState::Waiting(_) | PeerState::Moving { .. } | PeerState::Done) => {}
            // The PIN is asked for there, and files are chosen there.
            Some(PeerState::Pin { .. }) => self.open_window(),
            _ if typed.trim().is_empty() => self.open_window(),
            _ => {
                let cargo = Cargo::Text(typed.as_str().into());
                if let Err(note) = self.send_to(device, cargo, batch) {
                    self.state().view.note = Some(note);
                }
            }
        }
    }
}

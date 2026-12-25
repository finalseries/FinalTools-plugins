//! The panel: what to send, the devices to send it to, and what is on its way. [`draw`] makes the tree from the [`State`];
//! [`Hub::event`] does what the person asks for.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Node, RowButton, TextStyle, Tree};

use crate::hub::{Cargo, Device, Hub, Item, Stage, State, Transfer};
use crate::proto::{clean, size, MAX_FILES, PORT};
use crate::settings::folder;

/// Rows of files. More are sent, and said by their number.
const ROWS: usize = 50;
/// Transfers with a bar of their own.
const BARS: usize = 4;
/// Transfers that may be on their way at once.
const MOST: usize = 20;
/// Folders inside each other that are looked into.
const DEEPEST: usize = 24;
/// Characters of a path.
const PATH: usize = 120;

/// What only matters while the panel is open.
#[derive(Debug, Default)]
pub struct View {
    pub settings: bool,
    pub items: Arc<Vec<Item>>,
    /// The input box.
    pub typed: String,
    /// The name in its field, until it is taken over.
    pub name: Option<String>,
    /// What is typed as a PIN, and for which transfer.
    pub pin: (u64, String),
    pub address: String,
    /// Devices are looked for.
    pub looking: bool,
    /// Folders are read.
    pub reading: bool,
    /// No port could be had.
    pub deaf: bool,
    /// What went wrong last.
    pub note: Option<String>,
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn text(id: &str, text: impl Into<String>, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn hint(id: &str, words: impl Into<String>) -> Node {
    text(id, words, TextStyle::Hint)
}

fn button(id: &str, label: &str) -> Node {
    let label = label.into();
    let (enabled, strong) = (true, false);
    node(
        id,
        Kind::Button {
            label,
            enabled,
            strong,
        },
    )
}

fn field(id: &str, value: &str, placeholder: &str) -> Node {
    let (value, placeholder) = (value.into(), placeholder.into());
    let masked = false;
    node(
        id,
        Kind::TextField {
            value,
            placeholder,
            masked,
        },
    )
}

fn row(id: &str, children: Vec<Node>) -> Node {
    node(id, Kind::Row { children })
}

fn list(id: &str, rows: Vec<ListRow>) -> Node {
    node(id, Kind::List { rows })
}

fn line(
    id: String,
    title: String,
    subtitle: String,
    right: String,
    buttons: &[(&str, &str)],
) -> ListRow {
    let button = |(id, label): &(&str, &str)| RowButton {
        id: (*id).into(),
        label: (*label).into(),
    };
    ListRow {
        id,
        icon: None,
        title,
        subtitle,
        right,
        buttons: buttons.iter().map(button).collect(),
    }
}

/// A path as a person reads it, its end rather than its beginning.
fn path(path: &Path) -> String {
    let whole = path.display().to_string();
    let count = whole.chars().count();
    if count <= PATH {
        return clean(&whole, PATH);
    }
    let end: String = whole.chars().skip(count - PATH + 1).collect();
    format!("…{}", clean(&end, PATH))
}

/// What would be sent now: the text in the input box, or else the files.
fn cargo(state: &State) -> Option<Cargo> {
    let typed = &state.view.typed;
    if !typed.trim().is_empty() {
        return Some(Cargo::Text(typed.as_str().into()));
    }
    let items = &state.view.items;
    (!items.is_empty()).then(|| Cargo::Files(items.clone()))
}

pub fn draw(state: &State) -> Tree {
    let children = if state.view.settings {
        settings(state)
    } else {
        front(state)
    };
    let root = node("root", Kind::Column { children });
    Tree { root }
}

fn front(state: &State) -> Vec<Node> {
    let view = &state.view;
    let mut all = Vec::new();
    if view.deaf {
        let words = "没有打开网络端口，现在不能收发。请关掉面板再打开一次。";
        all.push(text("deaf", words, TextStyle::Body));
    }
    if let Some(note) = &view.note {
        all.push(text("note", note, TextStyle::Body));
    }
    // The oldest: another that comes meanwhile does not take its place.
    let pin = |t: &&Transfer| matches!(t.stage, Stage::Pin(_));
    if let Some(Transfer { id, who, stage, .. }) = state.transfers.iter().rfind(pin) {
        let words = match stage {
            Stage::Pin(true) => format!("PIN 不对。再填一次「{who}」上设的 PIN"),
            _ => format!("「{who}」要先填 PIN"),
        };
        all.push(text("pin-text", words, TextStyle::Body));
        let typed = match &view.pin {
            (of, typed) if of == id => typed,
            _ => "",
        };
        let children = vec![
            field(&format!("pin{id}"), typed, "PIN"),
            button(&format!("go{id}"), "继续发送"),
            button(&format!("stop{id}"), "取消"),
        ];
        all.push(row("pin-row", children));
        all.push(node("pin-line", Kind::Divider));
    }
    all.extend(moving(state));
    all.extend(chosen(state));
    all.push(node("line", Kind::Divider));
    all.extend(devices(state));
    all.extend(past(state));
    let alias = &state.settings.alias;
    let words = if state.settings.receive {
        let to = path(&folder(&state.settings));
        format!("别的设备看到的名称是「{alias}」。收到的文件存到 {to}")
    } else {
        format!("别的设备看到的名称是「{alias}」。现在不接收")
    };
    all.push(node("end-line", Kind::Divider));
    let children = vec![hint("own", words), button("settings", "设置")];
    all.push(row("end", children));
    all
}

/// What is to be sent.
fn chosen(state: &State) -> Vec<Node> {
    let view = &state.view;
    if let Some(Cargo::Text(typed)) = cargo(state) {
        let mut all = vec![text("typed", clean(&typed, 200), TextStyle::Body)];
        let files = match view.items.len() {
            0 => "",
            _ => "清空输入框，就改为发送选好的文件。",
        };
        all.push(hint(
            "typed-hint",
            format!("按一台设备，把输入框里的文字发过去。{files}"),
        ));
        return all;
    }
    let items = &view.items;
    let mut all = vec![node(
        "drop",
        Kind::DropZone {
            label: "把文件拖到这里".into(),
            accept: Vec::new(),
            multiple: true,
            slim: !items.is_empty(),
        },
    )];
    let mut buttons = vec![button("files", "选择文件"), button("folder", "选择文件夹")];
    if !items.is_empty() {
        buttons.push(button("clear", "清空"));
    }
    all.push(row("choose", buttons));
    if view.reading {
        all.push(hint("reading", "正在读取文件夹……"));
    }
    if items.is_empty() {
        all.push(hint("nothing", "也可以直接在输入框里打字，把文字发过去。"));
        return all;
    }
    let of = |(at, item): (usize, &Item)| {
        let name = clean(&item.name, PATH);
        let size = size(item.size);
        line(
            format!("i{at}"),
            name,
            String::new(),
            size,
            &[("remove", "移除")],
        )
    };
    let rows = items.iter().enumerate().take(ROWS).map(of).collect();
    all.push(list("items", rows));
    let sum = items.iter().fold(0u64, |sum, i| sum.saturating_add(i.size));
    let more = match items.len().checked_sub(ROWS) {
        Some(more) if more > 0 => format!("（还有 {more} 个没有列出）"),
        _ => String::new(),
    };
    let words = format!(
        "共 {} 个文件，{}{more}。按一台设备就发送。",
        items.len(),
        size(sum)
    );
    all.push(hint("sum", words));
    all
}

fn devices(state: &State) -> Vec<Node> {
    let view = &state.view;
    let ready = cargo(state).is_some();
    let mut head = vec![text("devices-title", "附近的设备", TextStyle::Body)];
    if view.looking {
        head.push(hint("looking", "正在寻找……"));
    } else {
        head.push(button("look", "重新寻找"));
    }
    let mut all = vec![row("devices-head", head)];
    let of = |d: &Device| {
        let mut about = vec![d.model.clone(), d.at.ip.to_string()];
        if !d.at.secure {
            about.push("未加密".into());
        }
        about.retain(|a| !a.is_empty());
        let send: &[_] = if ready { &[("send", "发送")] } else { &[] };
        line(
            format!("d{}", d.id),
            d.alias.clone(),
            about.join(" · "),
            String::new(),
            send,
        )
    };
    if !state.devices.is_empty() {
        all.push(list("devices", state.devices.iter().map(of).collect()));
    } else if !view.looking {
        let words = "没有找到。请看对方有没有打开 LocalSend，和这台电脑是不是在同一个网络里，以及 Windows 防火墙有没有放行。";
        all.push(hint("none", words));
    }
    if !view.looking {
        let children = vec![
            field(
                "address",
                &view.address,
                "找不到时，填对方的 IP 地址，例如 192.168.1.20",
            ),
            button("add", "添加"),
        ];
        all.push(row("add-row", children));
    }
    all
}

/// What is on its way, above all else: the person waits for it.
fn moving(state: &State) -> Vec<Node> {
    let mut all = Vec::new();
    let bar = |t: &&Transfer| matches!(t.stage, Stage::Waiting | Stage::Moving);
    let words = |t: &Transfer| match (&t.stage, t.out) {
        (Stage::Waiting, _) => format!("等「{}」接收：{}", t.who, t.what),
        (_, true) => format!("发给「{}」：{}", t.who, t.what),
        (_, false) => format!("来自「{}」：{}", t.who, t.what),
    };
    for t in state.transfers.iter().filter(bar).take(BARS) {
        let id = |of: &str| format!("{of}{}", t.id);
        let (moved, value) = part(t);
        let mut children = vec![text(&id("w"), words(t), TextStyle::Body)];
        if !moved.is_empty() {
            children.push(hint(&id("p"), moved));
        }
        children.push(button(&id("stop"), "取消"));
        all.push(row(&id("r"), children));
        all.push(node(&id("b"), Kind::Progress { value }));
    }
    // All the others, so that each can be stopped; there are no more than [`MOST`].
    let more = state.transfers.iter().filter(bar).skip(BARS);
    let of = |t: &Transfer| {
        let id = format!("m{}", t.id);
        line(id, words(t), String::new(), part(t).0, &[("stop", "取消")])
    };
    let more: Vec<ListRow> = more.map(of).collect();
    if !more.is_empty() {
        all.push(list("more", more));
    }
    if !all.is_empty() {
        all.push(node("moving-line", Kind::Divider));
    }
    all
}

fn past(state: &State) -> Vec<Node> {
    let of = |t: &Transfer| {
        let shown = t.text.as_ref().map(|text| clean(text, 60));
        let what = shown.as_ref().unwrap_or(&t.what);
        let title = match t.out {
            true => format!("发给「{}」：{what}", t.who),
            false => format!("来自「{}」：{what}", t.who),
        };
        let subtitle = match &t.stage {
            Stage::Failed(why) => why.clone(),
            _ if t.out => "已发送".into(),
            _ => "已收到".into(),
        };
        let mut buttons = Vec::new();
        if t.at.is_some() {
            buttons.push(("reveal", "打开文件夹"));
        }
        if t.text.is_some() {
            buttons.push(("copy", "复制"));
        }
        if t.job.is_some() && matches!(t.stage, Stage::Failed(_)) {
            buttons.push(("again", "重试"));
        }
        let right = if t.text.is_some() {
            String::new()
        } else {
            size(t.total)
        };
        line(format!("t{}", t.id), title, subtitle, right, &buttons)
    };
    let over: Vec<ListRow> = state
        .transfers
        .iter()
        .filter(|t| t.stage.over())
        .map(of)
        .collect();
    if over.is_empty() {
        return Vec::new();
    }
    let head = vec![
        text("past-title", "传输记录", TextStyle::Body),
        button("forget", "清除记录"),
    ];
    vec![
        node("past-line", Kind::Divider),
        row("past-head", head),
        list("past", over),
    ]
}

/// How far it is, in words and for the bar.
fn part(t: &Transfer) -> (String, Option<f32>) {
    let Some(since) = t.since.filter(|_| t.stage == Stage::Moving) else {
        return (String::new(), None);
    };
    let moved = t.moved.load(Ordering::Relaxed).min(t.total);
    let part = match t.total {
        0 => 1.0,
        total => (moved as f64 / total as f64).clamp(0.0, 1.0),
    };
    let speed = moved as f64 / since.elapsed().as_secs_f64().max(0.001);
    let mut words = format!("{:.0}%", (part * 100.0).floor());
    // At first it says nothing but how fast this computer fills its own buffers.
    if since.elapsed().as_secs() >= 1 {
        words += &format!(" · {}/s", size(speed as u64));
    }
    (words, Some(part as f32))
}

fn settings(state: &State) -> Vec<Node> {
    let (settings, view) = (&state.settings, &state.view);
    let name = view.name.as_ref().unwrap_or(&settings.alias);
    let toggle = Kind::Toggle {
        label: "接收别的设备发来的文件和文字".into(),
        on: settings.receive,
        check: false,
        enabled: true,
    };
    let mut place = vec![
        text(
            "to",
            format!("收到的文件存到 {}", path(&folder(settings))),
            TextStyle::Body,
        ),
        button("to-change", "更改"),
    ];
    if settings.folder.is_some() {
        place.push(button("to-usual", "改回「下载」"));
    }
    let mut all = vec![
        row("settings-head", vec![button("back", "返回"), text("settings-title", "设置", TextStyle::Title)]),
        hint("name-hint", "别的设备看到的名称"),
        field("name", name, "留空就用电脑的名称"),
        node("receive", toggle),
        hint(
            "receive-hint",
            "打开时，关掉面板也能收，每次都会先问你。关掉时只能发送，面板关着的时候别的设备看不到这台电脑。",
        ),
        row("to-row", place),
        node("trusted-line", Kind::Divider),
        text("trusted-title", "不用询问、直接接收的设备", TextStyle::Body),
    ];
    if settings.trusted.is_empty() {
        all.push(hint(
            "trusted-none",
            "没有。有设备发文件来的时候，可以在询问的窗口里勾选。",
        ));
    } else {
        let of = |(at, t): (usize, &crate::settings::Trusted)| {
            let about = format!("指纹 {}", clean(&t.fingerprint, 16));
            line(
                format!("k{at}"),
                clean(&t.alias, 40),
                about,
                String::new(),
                &[("remove", "移除")],
            )
        };
        let rows = settings
            .trusted
            .iter()
            .enumerate()
            .take(200)
            .map(of)
            .collect();
        all.push(list("trusted", rows));
    }
    all
}

/// What was found at the places a person chose.
#[derive(Default)]
struct Found {
    items: Vec<Item>,
    /// There were more than can be sent.
    more: bool,
    /// Files and folders that could not be read, or are not gone into.
    left: usize,
}

/// The files at these places, and those in the folders among them.
fn collect(places: Vec<PathBuf>) -> Found {
    fn add(path: &Path, name: String, deep: usize, found: &mut Found) {
        // Not what a link leads to: it may be a folder that this one is in.
        let about = match path.symlink_metadata() {
            Ok(about) if about.is_file() || (about.is_dir() && deep < DEEPEST) => about,
            _ => return found.left += 1,
        };
        if about.is_file() {
            if found.items.len() >= MAX_FILES {
                return found.more = true;
            }
            let (path, size) = (path.into(), about.len());
            return found.items.push(Item { path, name, size });
        }
        let Ok(entries) = std::fs::read_dir(path) else {
            return found.left += 1;
        };
        let mut within: Vec<PathBuf> = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => within.push(entry.path()),
                Err(_) => found.left += 1,
            }
        }
        within.sort();
        for path in within {
            if found.more {
                break;
            }
            let own = path.file_name().unwrap_or_default().to_string_lossy();
            add(&path, format!("{name}/{own}"), deep + 1, found);
        }
    }
    let mut found = Found::default();
    for path in places {
        if found.more {
            break;
        }
        // A drive has no name.
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = name.unwrap_or_else(|| "磁盘".into());
        add(&path, name, 0, &mut found);
    }
    found
}

/// An address as a person types it, with a port or without.
fn typed_address(text: &str) -> Option<(std::net::IpAddr, u16)> {
    let text = text.trim().replace('：', ":").replace('。', ".");
    if let Ok(at) = text.parse::<std::net::SocketAddrV4>() {
        return Some(((*at.ip()).into(), at.port()));
    }
    Some((text.parse::<std::net::Ipv4Addr>().ok()?.into(), PORT))
}

/// Whether no other transfer can begin now, which is said then.
fn full(state: &mut State) -> bool {
    let full = state.transfers.iter().filter(|t| !t.stage.over()).count() >= MOST;
    if full {
        let note = format!("同时最多传 {MOST} 项，等其中一项结束再发。");
        state.view.note = Some(note);
    }
    full
}

/// The transfer a PIN's field is for.
fn pin_of(id: &str) -> Option<u64> {
    id.strip_prefix("pin")?.parse().ok()
}

/// The number behind the letter in a row's id.
fn number<T: std::str::FromStr>(id: &str) -> Option<T> {
    id.get(1..)?.parse().ok()
}

impl Hub {
    pub fn typed(&self, text: String) {
        let mut state = self.state();
        state.view.typed = text;
        state.draw();
    }

    /// What needs a while goes to a thread: FinalTools waits until this is done.
    pub fn event(self: &Arc<Hub>, event: Event) {
        self.state().view.note = None;
        match event {
            Event::Clicked { id } => self.pressed(&id),
            Event::Dropped { files, .. } => {
                let paths = files.into_iter().filter_map(|f| Some(f.path?.into()));
                self.take(self.panel(), paths.collect());
            }
            Event::Changed { id, value } => {
                let mut state = self.state();
                match id.as_str() {
                    "address" => state.view.address = value,
                    "name" => state.view.name = Some(value),
                    id => {
                        if let Some(id) = pin_of(id) {
                            state.view.pin = (id, value);
                        }
                    }
                }
            }
            Event::Submitted { id, value } if pin_of(&id).is_some() => {
                let id = pin_of(&id).unwrap_or_default();
                self.state().view.pin = (id, value);
                self.go_on(id);
            }
            Event::Submitted { id, value } => {
                {
                    let view = &mut self.state().view;
                    match id.as_str() {
                        "address" => view.address = value,
                        "name" => view.name = Some(value),
                        _ => {}
                    }
                }
                match id.as_str() {
                    "address" => self.add(),
                    "name" => self.rename(),
                    _ => {}
                }
            }
            Event::Switched { id, on } if id == "receive" => {
                self.change(|state| {
                    state.settings.receive = on;
                    self.store.keep(&state.settings);
                });
                self.tend();
            }
            Event::RowClicked { list, row } if list == "devices" => self.send_to(&row),
            Event::RowButton { list, row, button } => match list.as_str() {
                "devices" => self.send_to(&row),
                "items" => {
                    let mut state = self.state();
                    let mut items = state.view.items.to_vec();
                    if let Some(at) = number::<usize>(&row).filter(|at| *at < items.len()) {
                        items.remove(at);
                        state.view.items = Arc::new(items);
                    }
                }
                "trusted" => {
                    let mut state = self.state();
                    let trusted = &mut state.settings.trusted;
                    if let Some(at) = number::<usize>(&row).filter(|at| *at < trusted.len()) {
                        trusted.remove(at);
                        self.store.keep(&state.settings);
                    }
                }
                "more" => {
                    if let Some(id) = number(&row) {
                        self.cancel(id);
                    }
                }
                "past" => self.past(number(&row), &button),
                _ => {}
            },
            _ => {}
        }
        self.state().draw();
    }

    fn pressed(self: &Arc<Hub>, id: &str) {
        // A choice may take longer than the panel is there.
        let (hub, panel) = (self.clone(), self.panel());
        match id {
            "files" => {
                std::thread::spawn(move || hub.take(panel, hub.desktop.files()));
            }
            "folder" => {
                std::thread::spawn(move || {
                    hub.take(
                        panel,
                        hub.desktop
                            .folder("选择要发送的文件夹")
                            .into_iter()
                            .collect(),
                    )
                });
            }
            "clear" => self.state().view.items = Arc::default(),
            "look" => self.look(true),
            "add" => self.add(),
            "settings" => self.state().view.settings = true,
            "back" => {
                self.rename();
                self.state().view.settings = false;
            }
            "to-change" => {
                std::thread::spawn(move || {
                    let chosen = hub.desktop.folder("选择保存收到的文件的文件夹");
                    if chosen.is_some() {
                        hub.save_to(chosen);
                    }
                });
            }
            "to-usual" => self.save_to(None),
            "forget" => self.state().transfers.retain(|t| !t.stage.over()),
            _ => {
                if let Some(id) = id.strip_prefix("go").and_then(|id| id.parse().ok()) {
                    self.go_on(id);
                } else if let Some(id) = id.strip_prefix("stop").and_then(|id| id.parse().ok()) {
                    self.cancel(id);
                }
            }
        }
    }

    fn save_to(&self, folder: Option<PathBuf>) {
        self.change(|state| {
            if folder.as_ref().is_some_and(|f| f.to_str().is_none()) {
                state.view.note = Some("记不住这个文件夹的名称，请换一个。".into());
                return;
            }
            state.settings.folder = folder;
            self.store.keep(&state.settings);
        });
    }

    /// Takes over the name in its field. The others hear it with the next announcement.
    pub fn rename(&self) {
        let mut state = self.state();
        if let Some(name) = state.view.name.take() {
            state.settings.name(&name);
            self.store.keep(&state.settings);
        }
    }

    /// Which panel this is.
    fn panel(&self) -> u64 {
        self.state().panels
    }

    /// Adds files, and what is in folders, to what is to be sent from this panel.
    fn take(self: &Arc<Hub>, panel: u64, places: Vec<PathBuf>) {
        let here = |state: &mut State| {
            let here = state.panels == panel;
            state.view.reading |= here;
            here
        };
        if places.is_empty() || !self.change(here) {
            return;
        }
        let hub = self.clone();
        std::thread::spawn(move || {
            let Found {
                items: new,
                mut more,
                left,
            } = collect(places);
            hub.change(|state| {
                // Another panel starts with nothing chosen.
                if state.panels != panel {
                    return;
                }
                state.view.reading = false;
                let mut items = state.view.items.to_vec();
                for item in new {
                    if items.iter().any(|i| i.path == item.path) {
                        continue;
                    }
                    if items.len() >= MAX_FILES {
                        more = true;
                        break;
                    }
                    items.push(item);
                }
                state.view.items = Arc::new(items);
                let mut note = String::new();
                if more {
                    note += &format!("一次最多发送 {MAX_FILES} 个文件，其余的没有加进来。");
                }
                if left > 0 {
                    note +=
                        &format!("有 {left} 项没有加进来：读不了，是链接，或者文件夹套得太深。");
                }
                if !note.is_empty() {
                    state.view.note = Some(note);
                }
            });
        });
    }

    fn send_to(self: &Arc<Hub>, row: &str) {
        let found = {
            let mut state = self.state();
            let cargo = cargo(&state);
            if cargo.is_none() {
                state.view.note = Some("先拖入文件，或者在输入框里打字。".into());
            }
            if full(&mut state) {
                return;
            }
            let id = number::<u64>(row);
            let device = state.devices.iter().find(|d| Some(d.id) == id).cloned();
            device.zip(cargo)
        };
        if let Some((device, cargo)) = found {
            self.send(device, cargo, None);
        }
    }

    /// Goes on with the PIN that was typed for this transfer.
    fn go_on(self: &Arc<Hub>, id: u64) {
        let found = {
            let mut state = self.state();
            let (of, typed) = &state.view.pin;
            let pin = typed.trim().to_string();
            if *of != id || pin.is_empty() {
                return;
            }
            let waits = |t: &&mut Transfer| matches!(t.stage, Stage::Pin(_));
            let job = state.transfer(id).filter(waits).and_then(|t| t.job.clone());
            state.view.pin = Default::default();
            job.map(|job| (job, pin))
        };
        if let Some(((device, cargo), pin)) = found {
            self.send(device, cargo, Some((id, pin)));
        }
    }

    /// Asks the device at the address that was typed who it is.
    fn add(self: &Arc<Hub>) {
        let typed = self.state().view.address.clone();
        if typed.trim().is_empty() {
            return;
        }
        let Some((ip, port)) = typed_address(&typed) else {
            let note = "这不是 IP 地址。它像 192.168.1.20，在对方的 LocalSend 里能看到。";
            self.state().view.note = Some(note.into());
            return;
        };
        let hub = self.clone();
        std::thread::spawn(move || {
            let there = hub.meet(ip, port);
            hub.change(|state| {
                if there {
                    state.view.address.clear();
                } else {
                    let note = format!("{ip} 没有回应。请看对方有没有打开 LocalSend。");
                    state.view.note = Some(note);
                }
            });
        });
    }

    fn past(self: &Arc<Hub>, id: Option<u64>, button: &str) {
        let (at, text, job) = {
            let mut state = self.state();
            let Some(transfer) = id.and_then(|id| state.transfer(id)) else {
                return;
            };
            (
                transfer.at.clone(),
                transfer.text.clone(),
                transfer.job.clone(),
            )
        };
        let hub = self.clone();
        match button {
            "reveal" => {
                std::thread::spawn(move || at.map(|at| hub.desktop.reveal(&at)));
            }
            "copy" => {
                std::thread::spawn(move || {
                    if !text.is_some_and(|text| hub.desktop.copy(&text)) {
                        let note = "没有复制：别的程序正占用剪贴板，请再按一次。";
                        hub.change(|state| state.view.note = Some(note.into()));
                    }
                });
            }
            "again" => {
                if let Some((device, cargo)) = job {
                    let mut state = self.state();
                    if full(&mut state) {
                        return;
                    }
                    // It may have another address by now.
                    let same = |d: &&Device| {
                        d.fingerprint == device.fingerprint && d.at.secure == device.at.secure
                    };
                    let device = state.devices.iter().find(same).cloned().unwrap_or(device);
                    drop(state);
                    self.change(|state| state.transfers.retain(|t| Some(t.id) != id));
                    self.send(device, cargo, None);
                }
            }
            _ => {}
        }
    }
}

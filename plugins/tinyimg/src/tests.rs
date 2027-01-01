//! The plug-in without FinalTools: messages in, frames out, real files in a folder of the test's own. The work is done when
//! a test says so ([`Panel::work`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use ft_plugin_guest::core::protocol::{
    FileId, FromPlugin, Header, HttpOutcome, Level as Loud, Method, RecordOutcome, RequestId,
    SaveOutcome, ToPlugin,
};
use ft_plugin_guest::core::settings::{Kind as Row, Page, Value};
use ft_plugin_guest::core::ui::{DroppedFile, Event, Kind, ListRow, Tree};
use ft_plugin_guest::{deliver, sent};

use crate::desktop::Desktop;
use crate::state::{State, MAX_FILES, MAX_FILE_BYTES, MAX_ON_WAY};
use crate::{tinify, TinyImg};

/// A folder that goes with the test.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("tinyimg-test-{}-{n}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }

    pub fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    pub fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).unwrap();
        let name = |e: std::io::Result<std::fs::DirEntry>| {
            e.unwrap().file_name().to_string_lossy().into_owned()
        };
        let mut names: Vec<String> = entries.map(name).collect();
        names.sort();
        names
    }

    fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Stands in for Windows, and notes what it was asked.
#[derive(Default)]
struct Desk {
    files: Mutex<Vec<PathBuf>>,
    copied: Mutex<Vec<PathBuf>>,
    /// The clipboard's number.
    clipboard: AtomicU32,
    revealed: Mutex<Vec<PathBuf>>,
    /// What happens while the file dialog is open, while an original goes to the recycle bin, or right after a copy.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Its recycle bin; without one nothing goes there.
    bin: Mutex<Option<PathBuf>>,
}

impl Desk {
    fn meanwhile(&self) {
        let what = self.meanwhile.lock().unwrap().take();
        if let Some(what) = what {
            what();
        }
    }
}

impl Desktop for Desk {
    fn choose(&self) -> Vec<PathBuf> {
        self.meanwhile();
        self.files.lock().unwrap().clone()
    }

    fn clipboard(&self) -> u32 {
        self.clipboard.load(Ordering::SeqCst)
    }

    fn copied(&self, at: u32) -> Option<Vec<PathBuf>> {
        self.meanwhile();
        (at == self.clipboard()).then(|| self.files.lock().unwrap().clone())
    }

    fn copy(&self, files: &[&Path], at: u32) -> Option<u32> {
        if at != self.clipboard() {
            return None;
        }
        *self.copied.lock().unwrap() = files.iter().map(|f| f.to_path_buf()).collect();
        // Emptied, and filled.
        let now = self.clipboard.fetch_add(2, Ordering::SeqCst) + 2;
        self.meanwhile();
        Some(now)
    }

    fn reveal(&self, file: &Path) {
        self.revealed.lock().unwrap().push(file.into());
    }

    fn recycle(&self, file: &Path) -> Option<PathBuf> {
        self.meanwhile();
        let bin = self.bin.lock().unwrap().clone()?;
        let to = bin.join(format!("$R{}", file.file_name()?.to_string_lossy()));
        std::fs::rename(file, &to).ok()?;
        Some(to)
    }
}

type Frame = (FromPlugin, Vec<u8>);

struct Panel {
    plugin: TinyImg,
    desk: Arc<Desk>,
    tree: Tree,
    /// Everything sent but the trees.
    out: Vec<Frame>,
}

impl Panel {
    fn open() -> Panel {
        Panel::open_with(Some(RecordOutcome::Empty), &[])
    }

    fn open_with(record: Option<RecordOutcome>, bytes: &[u8]) -> Panel {
        sent();
        let desk = Arc::new(Desk::default());
        let mut plugin = TinyImg::on(desk.clone(), false);
        // A FinalTools without a page for the settings, which has more of them in the panel.
        plugin.apart = |_| false;
        let nothing = r#"{"root":{"id":"none","kind":"divider"}}"#;
        let mut panel = Panel {
            plugin,
            desk,
            tree: serde_json::from_str(nothing).unwrap(),
            out: Vec::new(),
        };
        panel.tell(
            ToPlugin::Open {
                api: 2,
                record,
                app: None,
                account: None,
                answer: None,
            },
            bytes,
        );
        panel
    }

    fn cloud(key: &str) -> Panel {
        let mut panel = Panel::open();
        panel.click("cloud");
        panel.event(Event::Submitted {
            id: "key".into(),
            value: key.into(),
        });
        panel.out.clear();
        panel
    }

    fn tell(&mut self, message: ToPlugin, payload: &[u8]) {
        deliver(&mut self.plugin, message, payload);
        self.look();
    }

    fn look(&mut self) {
        for (message, payload) in sent() {
            assert_eq!(message.check(payload.len()), Ok(()));
            match message {
                FromPlugin::Ui { tree } => self.tree = tree,
                message => self.out.push((message, payload)),
            }
        }
    }

    /// Does what the threads would.
    fn work(&mut self) {
        loop {
            let task = self.plugin.shared.lock().next();
            match task {
                Some(task) => self.plugin.shared.run(task),
                None => break,
            }
        }
        self.plugin.shared.lock().draw();
        self.look();
    }

    fn event(&mut self, event: Event) {
        self.tell(ToPlugin::Event { event }, &[]);
    }

    fn click(&mut self, id: &str) {
        let button = self.tree.find(id).unwrap_or_else(|| panic!("no {id}"));
        assert!(matches!(button.kind, Kind::Button { enabled: true, .. }));
        self.event(Event::Clicked { id: id.into() });
    }

    fn input(&mut self, text: &str) {
        self.tell(ToPlugin::Input { text: text.into() }, &[]);
    }

    fn drop(&mut self, files: &[&Path]) {
        let dropped = |(i, path): (usize, &&Path)| DroppedFile {
            file: FileId(i as u32),
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            size: std::fs::metadata(path).map_or(1, |m| m.len()),
            path: Some(path.to_str().unwrap().into()),
        };
        self.event(Event::Dropped {
            id: "drop".into(),
            files: files.iter().enumerate().map(dropped).collect(),
        });
    }

    fn rows(&self) -> &[ListRow] {
        match self.tree.find("files").map(|n| &n.kind) {
            Some(Kind::List { rows }) => rows,
            _ => &[],
        }
    }

    fn said(&self, row: usize) -> &str {
        &self.rows()[row].subtitle
    }

    fn buttons(&self, row: usize) -> Vec<&str> {
        let buttons = self.rows()[row].buttons.iter();
        buttons.map(|b| b.id.as_str()).collect()
    }

    fn press(&mut self, row: usize, button: &str) {
        assert!(self.buttons(row).contains(&button), "{:?}", self.rows());
        self.event(Event::RowButton {
            list: "files".into(),
            row: self.rows()[row].id.clone(),
            button: button.into(),
        });
    }

    /// Has something happen to the state while Windows is asked for something.
    fn meanwhile(&self, what: impl FnOnce(&mut State) + Send + 'static) {
        let shared = self.plugin.shared.clone();
        let what = Box::new(move || what(&mut shared.lock()));
        *self.desk.meanwhile.lock().unwrap() = Some(what);
    }

    fn text(&self, id: &str) -> &str {
        match self.tree.find(id).map(|n| &n.kind) {
            Some(Kind::Text { text, .. }) => text,
            Some(Kind::Button { label, .. }) => label,
            other => panic!("{id}: {other:?}"),
        }
    }

    /// The requests sent since the last look at them.
    fn requests(&mut self) -> Vec<(RequestId, Method, String, String, Vec<u8>)> {
        let http = |(message, payload): Frame| match message {
            FromPlugin::Http {
                request,
                method,
                url,
                headers,
                ..
            } => Some((request, method, url, headers[0].value.clone(), payload)),
            _ => None,
        };
        std::mem::take(&mut self.out)
            .into_iter()
            .filter_map(http)
            .collect()
    }

    fn answer(&mut self, request: RequestId, status: u16, headers: &[(&str, &str)], body: &[u8]) {
        let header = |(name, value): &(&str, &str)| Header {
            name: (*name).into(),
            value: (*value).into(),
        };
        let headers = headers.iter().map(header).collect();
        let outcome = HttpOutcome::Response { status, headers };
        self.tell(ToPlugin::Http { request, outcome }, body);
        self.work();
    }

    fn notices(&mut self) -> Vec<(String, Loud)> {
        let notice = |(message, _): Frame| match message {
            FromPlugin::Notify { text, level } => Some((text, level)),
            _ => None,
        };
        std::mem::take(&mut self.out)
            .into_iter()
            .filter_map(notice)
            .collect()
    }

    /// The record sent to be kept, if one was.
    fn record(&mut self) -> Option<(RequestId, Vec<u8>)> {
        let save = |(message, payload): Frame| match message {
            FromPlugin::Save { request } => Some((request, payload)),
            _ => None,
        };
        std::mem::take(&mut self.out).into_iter().find_map(save)
    }
}

fn png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    e.set_color(png::ColorType::Rgba);
    e.set_compression(png::Compression::NoCompression);
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let data: Vec<u8> = pixels.flat_map(|(x, y)| pixel(x, y)).collect();
    e.write_header().unwrap().write_image_data(&data).unwrap();
    out
}

/// More than 256 colours, so that lossless and lossy differ, and large as it is.
fn picture() -> Vec<u8> {
    png(120, 80, |x, y| {
        [(x * 2) as u8, (y * 3) as u8, (x ^ y) as u8, 255]
    })
}

/// The same size as [`picture`], and smaller.
fn small_picture() -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, 120, 80);
    e.set_color(png::ColorType::Grayscale);
    let data = [9; 120 * 80];
    e.write_header().unwrap().write_image_data(&data).unwrap();
    out
}

fn testdata(name: &str) -> Vec<u8> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/");
    std::fs::read(format!("{dir}{name}")).unwrap()
}

#[test]
fn the_panel_opens_ready_to_take_pictures_and_says_they_stay_here() {
    let panel = Panel::open();
    let first = match &panel.tree.root.kind {
        Kind::Column { children } => &children[0],
        other => panic!("{other:?}"),
    };
    assert!(matches!(first.kind, Kind::DropZone { multiple: true, .. }));
    assert_eq!(panel.text("place-meaning"), "图片不会离开这台电脑");
    assert_eq!(panel.text("balanced"), "● 均衡");
    for absent in ["files", "summary", "key", "clear", "copy", "redo"] {
        assert!(panel.tree.find(absent).is_none(), "{absent}");
    }
}

#[test]
fn a_dropped_picture_is_compressed_and_saved_without_a_further_step() {
    let dir = Folder::new();
    let input = picture();
    let path = dir.file("照片 (1).png", &input);
    let mut panel = Panel::open();
    panel.drop(&[&path]);
    assert_eq!(panel.said(0), "排队中");
    assert_eq!(panel.buttons(0), ["remove"]);
    assert_eq!(panel.text("summary"), "正在压缩 0/1");
    assert!(panel.tree.find("progress").is_some() && panel.tree.find("copy").is_none());
    panel.work();
    assert_eq!(dir.names(), ["照片 (1).min.png", "照片 (1).png"]);
    assert_eq!(dir.read("照片 (1).png"), input, "the original is as it was");
    let output = dir.read("照片 (1).min.png");
    assert!(output.len() < input.len());
    assert!(tinyimg_core::check_complete(&output).is_ok());
    assert_eq!(panel.buttons(0), ["look", "reveal"]);
    assert!(panel.rows()[0].right.starts_with('−'), "{:?}", panel.rows());
    let summary = panel.text("summary");
    assert!(summary.starts_with("1 张已保存：37 KB → "), "{summary}");
    assert!(panel.tree.find("progress").is_none());
    panel.press(0, "reveal");
    let revealed = panel.desk.revealed.lock().unwrap().clone();
    assert_eq!(revealed, [path.with_file_name("照片 (1).min.png")]);
}

#[test]
fn what_cannot_be_done_is_said_on_its_row_and_the_rest_goes_on() {
    let dir = Folder::new();
    let mut moving = Vec::new();
    let mut e = png::Encoder::new(&mut moving, 64, 32);
    e.set_color(png::ColorType::Rgba);
    e.set_animated(2, 0).unwrap();
    let mut w = e.write_header().unwrap();
    w.write_image_data(&[255; 64 * 32 * 4]).unwrap();
    w.write_image_data(&[0; 64 * 32 * 4]).unwrap();
    w.finish().unwrap();
    let paths = [
        dir.0.join("gone.png"),
        dir.file("text.png", b"hello"),
        dir.file("empty.png", b""),
        dir.file("moving.png", &moving),
        dir.file("cut.png", &picture()[..200]),
        dir.file("good.png", &picture()),
    ];
    for mut panel in [Panel::open(), Panel::cloud("k")] {
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        panel.drop(&paths[..4]);
        panel.work();
        assert_eq!(panel.said(0), "失败：文件不见了");
        assert_eq!(panel.said(1), "失败：内容不是 PNG、JPG 或 WebP");
        assert_eq!(panel.said(2), "失败：空文件");
        assert_eq!(panel.said(3), "失败：暂不支持动图");
        assert_eq!(panel.buttons(0), ["retry"]);
        assert!((1..4).all(|i| panel.buttons(i).is_empty()));
        assert!(panel.requests().is_empty(), "nothing is uploaded");
    }
    let mut panel = Panel::open();
    panel.drop(&[&paths[4], &paths[5]]);
    panel.work();
    assert_eq!(panel.said(0), "失败：文件已损坏或不完整");
    let summary = panel.text("summary");
    assert!(summary.starts_with("1 张已保存") && summary.ends_with("1 张失败"));
    // The one that was not there comes back.
    std::fs::write(&paths[0], picture()).unwrap();
    panel.drop(&[&paths[0]]);
    panel.work();
    assert_eq!(panel.buttons(2), ["look", "reveal"]);
}

#[test]
fn files_the_host_reports_oddly_are_refused_before_they_are_read() {
    let mut panel = Panel::open();
    let file = |name: &str, size, path: Option<&str>| DroppedFile {
        file: FileId(1),
        name: name.into(),
        size,
        path: path.map(Into::into),
    };
    let files = vec![
        file("odd.png", 10, None),
        file("huge.png", MAX_FILE_BYTES + 1, Some("C:/huge.png")),
    ];
    let id = "drop".into();
    panel.event(Event::Dropped { id, files });
    panel.work();
    assert_eq!(panel.said(0), "失败：路径里有无法识别的字符，改名后再试");
    assert_eq!(panel.said(1), "失败：文件太大（64.0 MB，上限 64.0 MB）");
    panel.click("smaller");
    panel.click("redo");
    assert!(
        panel.said(0).starts_with("失败"),
        "no path, nothing to redo"
    );
}

#[test]
fn a_new_setting_redoes_the_pictures_in_place_when_asked() {
    let dir = Folder::new();
    let path = dir.file("a.png", &testdata("gradient.png"));
    let mut panel = Panel::open();
    panel.drop(&[&path]);
    panel.work();
    let balanced = dir.read("a.min.png");
    assert!(panel.tree.find("redo").is_none());
    panel.click("smaller");
    assert_eq!(panel.text("redo"), "按新设置重做 1 张");
    panel.work();
    assert_eq!(dir.read("a.min.png"), balanced, "not before it is asked");
    panel.click("redo");
    assert!(panel.tree.find("redo").is_none());
    panel.work();
    assert_eq!(dir.names(), ["a.min.png", "a.png"], "no second file");
    assert!(dir.read("a.min.png").len() < balanced.len());

    panel.input("30k 200px");
    assert_eq!(panel.text("limits"), "每张不超过 30 KB · 最长边 200 像素");
    panel.click("redo");
    panel.work();
    assert!(dir.read("a.min.png").len() <= 30_000);
    assert!(panel.said(0).contains("缩到 200×"), "{}", panel.said(0));
    // Back to the first settings by hand: the button goes when nothing differs.
    panel.input("");
    panel.click("balanced");
    assert!(panel.tree.find("redo").is_some());
    panel.input("30k 200px");
    panel.click("smaller");
    assert!(panel.tree.find("redo").is_none());
}

#[test]
fn a_result_takes_the_original_s_place_only_when_that_is_chosen() {
    let (dir, bin) = (Folder::new(), Folder::new());
    let input = testdata("photo.jpg");
    let path = dir.file("a.jpg", &input);
    let mut panel = Panel::open();
    *panel.desk.bin.lock().unwrap() = Some(bin.0.clone());
    assert_eq!(panel.text("beside"), "● 存到原图旁边");
    panel.drop(&[&path]);
    panel.work();
    assert_eq!(dir.names(), ["a.jpg", "a.min.jpg"]);
    assert_eq!(bin.names(), [""; 0]);

    // Chosen afterwards, it is done when asked, and the file beside it goes.
    panel.click("replace");
    let (_, record) = panel.record().expect("remembered");
    assert!(crate::settings::Settings::decode(&record).replace);
    assert_eq!(dir.read("a.jpg"), input);
    panel.click("redo");
    panel.work();
    assert_eq!(dir.names(), ["a.jpg"]);
    let balanced = dir.read("a.jpg");
    assert!(balanced.len() < input.len());
    assert_eq!(bin.read("$Ra.jpg"), input);
    assert!(
        panel.said(0).ends_with(" · 已替换原图"),
        "{}",
        panel.said(0)
    );
    assert!(panel.tree.find("redo").is_none());
    // The comparison is with the original.
    panel.press(0, "look");
    panel.work();
    assert!(panel.tree.find("look").is_some());

    // Other settings start from the original, and the bin gets no second file.
    panel.click("smaller");
    panel.click("redo");
    panel.work();
    assert!(dir.read("a.jpg").len() < balanced.len());
    assert_eq!((dir.names().len(), bin.names().len()), (1, 1));
    // What gives nothing smaller leaves the result there: it is all there is in that place.
    let smaller = dir.read("a.jpg");
    panel.click("lossless");
    panel.click("redo");
    panel.work();
    assert_eq!(panel.said(0), "失败：这样压不小，保留了之前的结果");
    assert_eq!(dir.read("a.jpg"), smaller);
    // Turned off again nothing is undone, and a bin emptied meanwhile is said.
    panel.click("beside");
    std::fs::remove_file(bin.0.join("$Ra.jpg")).unwrap();
    panel.click("balanced");
    panel.click("redo");
    panel.work();
    assert!(panel.said(0).contains("不在回收站里"), "{}", panel.said(0));
    assert_eq!(dir.read("a.jpg"), smaller);

    // A new picture under the old name is an original of its own.
    dir.file("a.jpg", &input);
    panel.drop(&[&path]);
    panel.work();
    assert_eq!(dir.names(), ["a.jpg", "a.min.jpg"]);
    assert_eq!(dir.read("a.jpg"), input);
}

#[test]
fn an_original_that_cannot_be_recycled_or_just_changed_stays() {
    let dir = Folder::new();
    let input = picture();
    let path = dir.file("a.png", &input);
    let mut panel = Panel::open();
    panel.click("replace");
    let label = match &panel.tree.find("drop").unwrap().kind {
        Kind::DropZone { label, .. } => label.clone(),
        other => panic!("{other:?}"),
    };
    assert!(label.ends_with("压缩后替换原图"));
    panel.drop(&[&path]);
    panel.work();
    assert_eq!(dir.names(), ["a.min.png", "a.png"]);
    assert_eq!(dir.read("a.png"), input);
    assert!(panel.said(0).contains("没有替换"), "{}", panel.said(0));
    assert!(panel.tree.find("redo").is_none(), "it would end the same");

    // Changed between the reading and the writing: Tinify takes its time.
    let bin = Folder::new();
    let mut panel = Panel::cloud("k");
    *panel.desk.bin.lock().unwrap() = Some(bin.0.clone());
    panel.click("replace");
    panel.out.clear();
    let path = dir.file("b.png", &input);
    panel.drop(&[&path]);
    panel.work();
    let up = panel.requests().remove(0).0;
    panel.answer(up, 201, &[("Location", OUTPUT)], &[]);
    let down = panel.requests().remove(0).0;
    dir.file("b.png", b"the person's edit");
    panel.answer(down, 200, &[], &small_picture());
    assert_eq!(panel.said(0), "失败：原图刚被改过，没有替换");
    assert_eq!(dir.read("b.png"), b"the person's edit");
    assert_eq!(panel.rows()[0].buttons[0].label, "重新上传到 Tinify");
    assert_eq!(bin.names(), [""; 0]);
}

/// Regression: the settings were those of the moment the files had been looked at, so that a picture pasted for this
/// computer went to Tinify.
#[test]
fn what_is_handed_in_gets_the_settings_of_that_moment() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    let order = panel.plugin.shared.lock().order();
    panel.plugin.shared.lock().settings.cloud = true;
    panel.plugin.shared.lock().settings.key = "k".into();
    crate::take_in(&panel.plugin.shared, vec![path], order);
    panel.work();
    assert!(panel.requests().is_empty());
    assert_eq!(dir.names(), ["a.min.png", "a.png"]);
}

/// Tinify keeps no limits: a picture that was to have one went up without it.
#[test]
fn a_picture_with_a_limit_is_not_uploaded() {
    let dir = Folder::new();
    let path = dir.file("a.png", &testdata("gradient.png"));
    let mut panel = Panel::cloud("k");
    panel.input("oops");
    assert!(panel.text("limits").starts_with("看不懂「oops」"));
    panel.input("30k");
    assert!(panel.text("place-meaning").contains("不会上传"));
    assert!(panel.tree.find("levels").is_some());
    panel.drop(&[&path]);
    panel.work();
    assert!(panel.requests().is_empty());
    assert!(dir.read("a.min.png").len() <= 30_000);
    panel.input("");
    assert!(panel.tree.find("levels").is_none());
    assert_eq!(panel.text("redo"), "上传到 Tinify 重做 1 张");
}

/// Regression: the panel said that nothing would be uploaded while some still were to be.
#[test]
fn a_limit_does_not_hide_what_is_still_to_go_to_tinify() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::cloud("k");
    panel.drop(&[&path]);
    panel.input("30k");
    let said = panel.text("place-meaning");
    assert!(said.contains("之前加的 1 张仍会用 Tinify"), "{said}");
}

/// Regression: a copy that waited for a slow drive wrote over a later one.
#[test]
fn the_last_copy_asked_for_is_the_one_on_the_clipboard() {
    let dir = Folder::new();
    let (a, b) = (dir.file("a.png", b"a"), dir.file("b.png", b"b"));
    let desk = Desk::default();
    let copies = crate::Copies::default();
    let (first, second) = (copies.ask(&desk), copies.ask(&desk));
    assert_eq!(copies.copy(second, &desk, &[&b]), Some(true));
    assert_eq!(copies.copy(first, &desk, &[&a]), None);
    assert_eq!(desk.copied.lock().unwrap()[0], b);

    // Asked for before the one before was written, and in the middle of that.
    let first = copies.ask(&desk);
    let second = crate::Asked {
        copy: first.copy + 1,
        at: first.at + 1,
    };
    assert_eq!(copies.copy(first, &desk, &[&a]), Some(true));
    copies.ask(&desk);
    assert_eq!(copies.copy(second, &desk, &[&b]), Some(true));
    assert_eq!(*desk.copied.lock().unwrap(), [b]);
}

/// Regression: what another program had put on the clipboard meanwhile was written over, or taken for what was there.
#[test]
fn what_comes_on_the_clipboard_later_is_left_alone() {
    let dir = Folder::new();
    let a = dir.file("a.png", b"a");
    let desk = Desk::default();
    let copies = crate::Copies::default();
    for _ in 0..2 {
        let asked = copies.ask(&desk);
        desk.clipboard.fetch_add(1, Ordering::SeqCst);
        assert_eq!(copies.copy(asked, &desk, &[&a]), Some(false));
        assert_eq!(desk.copied(asked.at), None);
        assert!(desk.copied.lock().unwrap().is_empty());
        // Nor is it taken for one of these copies.
        let asked = copies.ask(&desk);
        assert_eq!(copies.copy(asked, &desk, &[&a]), Some(true));
        desk.copied.lock().unwrap().clear();
    }

    // Regression: right after one of these copies, with another one waiting that was asked for before it.
    let desk = Arc::new(desk);
    let first = copies.ask(&*desk);
    let second = crate::Asked {
        copy: first.copy + 1,
        ..first
    };
    let other = desk.clone();
    let program = move || {
        other.clipboard.fetch_add(1, Ordering::SeqCst);
    };
    *desk.meanwhile.lock().unwrap() = Some(Box::new(program));
    assert_eq!(copies.copy(first, &*desk, &[&a]), Some(true));
    copies.ask(&*desk);
    assert_eq!(copies.copy(second, &*desk, &[&a]), Some(false));
}

#[test]
fn a_paste_from_a_previous_opening_cannot_upload_files() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::cloud("k");
    *panel.desk.files.lock().unwrap() = vec![path];
    panel.meanwhile(|s| s.opened(Some(RecordOutcome::Empty), &[]));
    panel.click("paste");
    panel.work();
    assert!(panel.requests().is_empty());
    assert!(panel.rows().is_empty());
    assert_eq!(dir.names(), ["a.png"]);
}

#[test]
fn the_old_dialog_cannot_answer_the_new_one() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    *panel.desk.files.lock().unwrap() = vec![path];
    panel.meanwhile(|s| {
        s.opened(Some(RecordOutcome::Empty), &[]);
        s.choosing = Some(s.order());
    });
    panel.click("choose");
    assert!(panel.plugin.shared.lock().choosing.is_some());
    assert!(panel.rows().is_empty());
}

/// Regression: the pictures went where the settings had said when the dialog opened, whatever the panel said by then.
#[test]
fn nothing_is_added_when_the_dialog_outlives_where_pictures_go() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::cloud("k");
    *panel.desk.files.lock().unwrap() = vec![path];
    let changes: [fn(&mut State); 3] = [
        |s| s.settings.key = "another".into(),
        |s| s.settings.replace = true,
        |s| s.settings.cloud = false,
    ];
    for change in changes {
        panel.meanwhile(change);
        panel.click("choose");
        assert!(panel.rows().is_empty());
        assert!(panel.notices()[0].0.contains("请再选一次"));
    }
    // Where it goes is the same: the level is as it was asked for.
    panel.click("local");
    panel.meanwhile(|s| s.settings.level = crate::settings::Level::Smaller);
    panel.click("choose");
    assert_eq!(panel.rows().len(), 1);
    assert!(panel.notices().is_empty());
    // The panel was closed meanwhile.
    panel.click("clear");
    panel.meanwhile(State::closed);
    panel.click("choose");
    assert!(panel.plugin.shared.lock().files.is_empty());
}

/// Regression: one could be taken out of the list while its original went to the recycle bin.
#[test]
fn a_result_being_written_cannot_be_called_off() {
    let (dir, bin) = (Folder::new(), Folder::new());
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    *panel.desk.bin.lock().unwrap() = Some(bin.0.clone());
    panel.click("replace");
    panel.drop(&[&path]);
    let id = panel.rows()[0].id.parse().unwrap();
    panel.meanwhile(move |s| {
        s.draw();
        s.remove(id);
        s.clear();
        assert_eq!(s.writing, 1);
    });
    let task = panel.plugin.shared.lock().next().unwrap();
    panel.plugin.shared.run(task);
    panel.look();
    assert_eq!(panel.said(0), "正在保存…");
    assert!(panel.buttons(0).is_empty());
    panel.work();
    let said = panel.said(0);
    assert!(said.ends_with(" · 已替换原图"), "{said}");
    assert_eq!((dir.names().len(), bin.names().len()), (1, 1));
    panel.click("clear");
    assert!(panel.rows().is_empty());
}

/// Regression: the result of the picture there was before was written over with one of another.
#[test]
fn a_redo_does_not_take_another_picture_for_the_original() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    panel.drop(&[&path]);
    panel.work();
    let first = dir.read("a.min.png");
    dir.file("a.png", &testdata("gradient.png"));
    panel.click("smaller");
    panel.click("redo");
    panel.work();
    assert!(panel.said(0).contains("请重新添加"), "{}", panel.said(0));
    assert!(panel.buttons(0).is_empty());
    assert_eq!(dir.names(), ["a.min.png", "a.png"]);
    assert_eq!(dir.read("a.min.png"), first);
    panel.drop(&[&path]);
    panel.work();
    assert_eq!(dir.names(), ["a.min (1).png", "a.min.png", "a.png"]);
    assert_eq!(dir.read("a.min.png"), first);
}

/// Regression: only two numbers told one comparison from another, so a late one was taken for the third.
#[test]
fn a_late_comparison_is_not_taken_for_a_new_one() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    panel.drop(&[&path]);
    panel.work();
    panel.press(0, "look");
    let late = panel.plugin.shared.lock().next().unwrap();
    for _ in 0..4 {
        panel.press(0, "look");
    }
    let new = panel.plugin.shared.lock().next().unwrap();
    panel.out.clear();
    panel.plugin.shared.run(late);
    panel.work();
    assert_eq!(panel.text("look-state"), "正在准备对比…");
    assert!(panel.out.is_empty());
    panel.plugin.shared.run(new);
    panel.work();
    assert!(panel.tree.find("look").is_some());
}

/// Regression: the count went back when an answer came late.
#[test]
fn tinify_s_count_goes_back_only_with_a_new_month() {
    let dir = Folder::new();
    let paths: Vec<PathBuf> = (0..3)
        .map(|i| dir.file(&format!("{i}.png"), &picture()))
        .collect();
    let mut panel = Panel::cloud("k");
    panel.drop(&[&paths[0], &paths[1]]);
    panel.work();
    let sent = panel.requests();
    panel.answer(sent[1].0, 429, &[("Compression-Count", "13")], &[]);
    panel.answer(sent[0].0, 429, &[("Compression-Count", "12")], &[]);
    let said = |panel: &Panel, n: u32| {
        let state = panel.text("key-state");
        assert!(state.ends_with(&format!("本月已用 {n} 次")), "{state}");
    };
    said(&panel, 13);
    panel.drop(&[&paths[2]]);
    panel.work();
    let next = panel.requests().remove(0).0;
    panel.answer(next, 429, &[("Compression-Count", "1")], &[]);
    said(&panel, 1);

    // Regression: three sent together over the end of a month, the last of the old one answered last.
    panel.click("clear");
    let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    panel.drop(&paths);
    panel.work();
    let sent = panel.requests();
    let (old, new) = (
        "Thu, 31 Dec 2026 23:59:59 GMT",
        "Fri, 01 Jan 2027 00:00:01 GMT",
    );
    for (i, count, date, shown) in [(0, "499", old, 499), (1, "2", new, 2), (2, "500", old, 2)] {
        let headers = [("Compression-Count", count), ("Date", date)];
        panel.answer(sent[i].0, 429, &headers, &[]);
        said(&panel, shown);
    }
}

/// Regression: requests of pictures taken out of the list were not counted.
#[test]
fn no_more_are_on_their_way_after_the_list_was_cleared() {
    let dir = Folder::new();
    let paths: Vec<PathBuf> = (0..2 * MAX_ON_WAY)
        .map(|i| dir.file(&format!("{i}.png"), &picture()))
        .collect();
    let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let mut panel = Panel::cloud("k");
    panel.drop(&paths[..MAX_ON_WAY]);
    panel.work();
    let first = panel.requests();
    assert_eq!(first.len(), MAX_ON_WAY);
    panel.click("clear");
    panel.drop(&paths[MAX_ON_WAY..]);
    panel.work();
    assert!(panel.requests().is_empty());
    panel.answer(first[0].0, 500, &[], &[]);
    assert_eq!(panel.requests().len(), 1, "one answered, one more goes");
}

/// Regression: the file under the old name was taken for the same picture.
#[test]
fn another_picture_under_the_old_name_leaves_the_first_one_s_result() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    panel.drop(&[&path]);
    panel.work();
    let first = dir.read("a.min.png");
    panel.press(0, "look");
    panel.work();
    dir.file("a.png", &testdata("gradient.png"));
    panel.drop(&[&path]);
    assert!(panel.tree.find("look").is_none(), "it is of the one before");
    panel.work();
    assert_eq!(dir.names(), ["a.min (1).png", "a.min.png", "a.png"]);
    assert_eq!(dir.read("a.min.png"), first);
}

/// Regression: a result no smaller took the one before with it though the original was gone.
#[test]
fn the_last_copy_is_not_deleted() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    panel.drop(&[&path]);
    panel.work();
    panel.click("cloud");
    let (id, value) = ("key".into(), "k".into());
    panel.event(Event::Submitted { id, value });
    panel.out.clear();
    panel.click("redo");
    panel.work();
    let up = panel.requests().remove(0).0;
    panel.answer(up, 201, &[("Location", OUTPUT)], &[]);
    let down = panel.requests().remove(0).0;
    let kept = dir.read("a.min.png");
    std::fs::remove_file(&path).unwrap();
    // Whole, of the same size, and larger than the original was.
    let large = png(120, 80, |x, y| [x as u8, y as u8, (x * y) as u8, 254]);
    assert!(large.len() >= picture().len());
    panel.answer(down, 200, &[], &large);
    assert!(
        panel.said(0).contains("保留了之前的结果"),
        "{}",
        panel.said(0)
    );
    assert_eq!(dir.read("a.min.png"), kept);
}

#[test]
fn copied_pictures_that_are_gone_are_told_from_other_files() {
    let dir = Folder::new();
    let mut panel = Panel::open();
    *panel.desk.files.lock().unwrap() = vec![dir.0.join("gone.png"), dir.file("a.txt", b"")];
    panel.click("paste");
    let notices = panel.notices();
    assert!(notices[0].0.starts_with("1 个不是"));
    assert!(notices[1].0.starts_with("1 张图片不见了"));
}

/// The result may be all the person has left of the picture.
#[test]
fn a_failed_redo_keeps_the_result_there_is() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    panel.drop(&[&path]);
    panel.work();
    std::fs::remove_file(&path).unwrap();
    panel.click("smaller");
    panel.click("redo");
    panel.work();
    assert_eq!(panel.said(0), "失败：文件不见了");
    assert_eq!(dir.names(), ["a.min.png"]);
}

thread_local! {
    pub(crate) static LOCK_DISCARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[test]
fn a_locked_old_result_reports_its_temporary_name_without_losing_the_new_result() {
    for setting in ["smaller", "lossless"] {
        let dir = Folder::new();
        let path = dir.file("a.jpg", &testdata("photo.jpg"));
        let mut panel = Panel::open();
        panel.drop(&[&path]);
        panel.work();
        let result = dir.0.join("a.min.jpg");
        let previous = dir.read("a.min.jpg");
        panel.click(setting);
        panel.click("redo");
        LOCK_DISCARD.set(true);
        panel.work();
        let temporary = dir
            .names()
            .into_iter()
            .find(|name| name.ends_with(".tmp"))
            .unwrap_or_else(|| panic!("{setting}: {:?} {}", dir.names(), panel.said(0)));
        assert_eq!(dir.read(&temporary), previous);
        assert!(panel.said(0).contains(&temporary), "{}", panel.said(0));
        if setting == "smaller" {
            assert!(panel.text("summary").starts_with("1 张已保存"));
            assert!(dir.read("a.min.jpg").len() < previous.len());
        } else {
            assert_eq!(panel.text("summary"), "1 张已经够小");
            assert!(!result.exists());
        }
    }
}

#[test]
fn a_result_no_longer_smaller_goes_away() {
    let dir = Folder::new();
    let path = dir.file("a.jpg", &testdata("photo.jpg"));
    let mut panel = Panel::open();
    panel.drop(&[&path]);
    panel.work();
    assert_eq!(dir.names(), ["a.jpg", "a.min.jpg"]);
    panel.click("lossless");
    panel.click("redo");
    panel.work();
    assert_eq!(panel.said(0), "632 KB，无损模式不压缩 JPG");
    assert_eq!(dir.names(), ["a.jpg"]);
    assert_eq!(panel.text("summary"), "1 张已经够小");
}

#[test]
fn a_limit_that_is_not_kept_and_a_word_that_is_none_are_said() {
    let dir = Folder::new();
    let path = dir.file("a.png", &testdata("gradient.png"));
    let mut panel = Panel::open();
    panel.click("lossless");
    panel.input("20k 200");
    let limits = panel.text("limits");
    assert!(limits.starts_with("每张不超过 20 KB（无损时不保证）。看不懂「200」"));
    panel.drop(&[&path]);
    panel.work();
    assert!(
        panel.said(0).ends_with(" · 仍超过 20 KB"),
        "{}",
        panel.said(0)
    );
}

#[test]
fn the_same_file_again_is_the_same_row() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    panel.drop(&[&path, &path]);
    assert_eq!(panel.rows().len(), 1);
    panel.work();
    panel.drop(&[&path]);
    assert_eq!(panel.said(0), "排队中");
    panel.work();
    assert_eq!(dir.names(), ["a.min.png", "a.png"]);
}

#[test]
fn a_batch_keeps_the_first_row_and_retries_a_failed_picture_once() {
    let panel = Panel::open();
    let mut state = panel.plugin.shared.lock();
    let file = |path: &str, size| crate::state::Found {
        path: Some(path.into()),
        name: path.into(),
        size,
    };
    let mut batch = vec![file("photos/a.png", MAX_FILE_BYTES + 1)];
    batch.extend((0..32).map(|i| file(&format!("photos/{i}.png"), 1)));
    batch.extend([
        file("photos/./a.png", 2),
        file("photos/a.png", 3),
        file("photos/A.png", 4),
        file("photos//A.png", 5),
        file("", 6),
        file("", 7),
    ]);
    let order = state.order();
    state.add(batch, order);
    let files = &state.files;
    assert_eq!(files.len(), 36);
    assert_eq!(files[0].name, "photos/a.png");
    assert_eq!(files[0].size, 2);
    assert!(files[0].handed_in_again);
    assert_eq!(files[0].phase, crate::state::Phase::Queued);
    assert_eq!(files[33].size, 4);
    assert_eq!((files[34].size, files[35].size), (6, 7));
}

#[test]
fn a_picture_taken_out_leaves_nothing_behind() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    panel.drop(&[&path]);
    let task = panel.plugin.shared.lock().next().unwrap();
    panel.press(0, "remove");
    panel.plugin.shared.run(task);
    assert_eq!(dir.names(), ["a.png"]);
    // The same when the panel closes, whose next opening knows nothing of it.
    panel.drop(&[&path]);
    let task = panel.plugin.shared.lock().next().unwrap();
    panel.tell(ToPlugin::Close, &[]);
    let record = Some(RecordOutcome::Empty);
    panel.tell(
        ToPlugin::Open {
            api: 2,
            record,
            app: None,
            account: None,
            answer: None,
        },
        &[],
    );
    panel.plugin.shared.run(task);
    panel.work();
    assert_eq!(dir.names(), ["a.png"]);
    assert!(panel.rows().is_empty());
}

#[test]
fn an_unchanged_panel_is_sent_once_per_opening() {
    let mut state = State::new(Default::default());
    for _ in 0..2 {
        state.opened(None, &[]);
        state.draw();
        assert_eq!(sent(), [(FromPlugin::Ui { tree: state.tree() }, vec![])]);

        state.dirty = true;
        state.warn("warning");
        state.draw();
        assert!(!state.dirty);
        let warning = FromPlugin::Notify {
            text: "warning".into(),
            level: Loud::Warning,
        };
        assert_eq!(sent(), [(warning, vec![])]);
        state.closed();
    }
}

#[test]
fn a_closed_panel_draws_nothing() {
    let mut panel = Panel::open();
    panel.tell(ToPlugin::Close, &[]);
    deliver(
        &mut panel.plugin,
        ToPlugin::Input { text: "70".into() },
        &[],
    );
    assert_eq!(sent(), []);
}

#[test]
fn the_list_stops_at_its_limit_and_says_so() {
    let mut panel = Panel::open();
    let mut paths: Vec<PathBuf> = (0..MAX_FILES + 3)
        .map(|i| format!("C:/none/{i}.png").into())
        .collect();
    // Both are still known after the list fills, including the last accepted file.
    paths.push(paths[0].clone());
    paths.push(paths[MAX_FILES - 1].clone());
    let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    panel.drop(&paths);
    assert_eq!(panel.rows().len(), MAX_FILES);
    assert!(panel.notices()[0].0.contains("3 张没有加入"));
    panel.click("clear");
    assert!(panel.tree.find("files").is_none());
}

#[test]
fn before_and_after_are_shown_for_one_picture_at_a_time() {
    let dir = Folder::new();
    let (a, b) = (dir.file("a.png", &picture()), dir.file("b.png", &picture()));
    let mut panel = Panel::open();
    panel.drop(&[&a, &b]);
    panel.work();
    panel.press(0, "look");
    assert_eq!(panel.text("look-state"), "正在准备对比…");
    panel.work();
    let shown = |panel: &Panel| match panel.tree.find("look").map(|n| &n.kind) {
        Some(Kind::Picture { picture, .. }) => Some(*picture),
        _ => None,
    };
    let first = shown(&panel).expect("shown");
    let (message, png) = panel.out.pop().unwrap();
    assert!(matches!(message, FromPlugin::Picture { .. }));
    assert!(tinyimg_core::decode(&png).is_ok());
    // Another one, by its row, with a number of its own.
    let row = panel.rows()[1].id.clone();
    let list = "files".into();
    panel.event(Event::RowClicked { list, row });
    panel.work();
    assert_ne!(shown(&panel).expect("shown"), first);
    assert_eq!(panel.rows()[1].buttons[0].label, "收起对比");
    panel.press(1, "look");
    assert!(shown(&panel).is_none() && panel.tree.find("look-state").is_none());
    std::fs::remove_file(&a).unwrap();
    panel.press(0, "look");
    panel.work();
    assert!(panel.text("look-state").starts_with("无法对比"));
}

#[test]
fn pictures_come_from_a_dialog_and_from_the_clipboard_and_go_back_to_it() {
    let dir = Folder::new();
    let a = dir.file("a.png", &picture());
    let b = dir.file("b.PNG", &picture());
    let text = dir.file("c.txt", b"text");
    let mut panel = Panel::open();
    panel.click("paste");
    assert!(panel.notices()[0].0.starts_with("没有已复制的图片"));
    *panel.desk.files.lock().unwrap() = vec![a.clone(), text, dir.0.clone()];
    panel.click("paste");
    assert!(panel.notices()[0].0.starts_with("2 个不是"));
    *panel.desk.files.lock().unwrap() = vec![b.clone()];
    panel.click("choose");
    assert_eq!(panel.rows().len(), 2);
    assert_eq!(panel.text("choose"), "选择图片…");
    panel.work();
    assert_eq!(panel.text("copy"), "复制 2 张结果");
    panel.click("copy");
    let results = ["a.min.png", "b.min.PNG"].map(|n| dir.0.join(n));
    assert_eq!(*panel.desk.copied.lock().unwrap(), results);
    assert_eq!(panel.notices()[0].1, Loud::Info);
    for result in results {
        std::fs::remove_file(result).unwrap();
    }
    panel.click("copy");
    assert_eq!(panel.notices()[0].1, Loud::Warning);
}

const OUTPUT: &str = "https://api.tinify.com/output/abc";

#[test]
fn with_tinify_a_picture_goes_up_and_only_a_whole_one_like_it_is_saved() {
    let dir = Folder::new();
    let input = picture();
    let path = dir.file("a.png", &input);
    let mut panel = Panel::cloud("abc123XYZ");
    assert!(panel.text("place-meaning").contains("48 小时"));
    assert!(panel.tree.find("levels").is_none(), "Tinify decides");
    panel.drop(&[&path]);
    panel.work();
    let up = panel.requests().remove(0);
    assert_eq!((up.1, up.2.as_str()), (Method::Post, tinify::SHRINK));
    assert_eq!(up.3, "Basic YXBpOmFiYzEyM1hZWg==");
    assert_eq!(up.4, input);
    assert_eq!(panel.said(0), "正在上传到 Tinify…");
    let headers = [("location", OUTPUT), ("Compression-Count", "12")];
    panel.answer(up.0, 201, &headers, b"{}");
    let down = panel.requests().remove(0);
    assert_eq!((down.1, down.2.as_str()), (Method::Get, OUTPUT));
    assert_eq!(down.3, up.3, "with the same key");
    assert!(panel.text("key-state").ends_with("本月已用 12 次"));

    let photo_sized = png(10, 10, |_, _| [7; 4]);
    let mut request = down.0;
    for (body, why) in [
        (&b""[..], "Tinify 回传了空内容"),
        (&input[..300], "Tinify 回传的文件不完整或无法解码"),
        (&photo_sized, "Tinify 回传的图片格式或尺寸与原图不符"),
    ] {
        panel.answer(request, 200, &[], body);
        assert_eq!(panel.said(0), format!("失败：{why}"));
        assert_eq!(dir.names(), ["a.png"]);
        assert_eq!(panel.rows()[0].buttons[0].label, "重新从 Tinify 下载");
        panel.press(0, "retry");
        let again = panel.requests().remove(0);
        assert_eq!((again.1, again.2.as_str()), (Method::Get, OUTPUT));
        request = again.0;
    }
    panel.answer(request, 200, &[], &small_picture());
    assert_eq!(dir.read("a.min.png"), small_picture());
    assert_eq!(panel.buttons(0), ["look", "reveal"]);
}

/// Regression: a JPEG cut off and closed with an end marker was taken for a result.
#[test]
fn a_cut_off_jpeg_from_tinify_is_no_result() {
    let dir = Folder::new();
    let photo = testdata("photo.jpg");
    // The same picture with a comment, so that the whole photo is a smaller answer.
    let mut input = photo.clone();
    let mut comment = vec![0xFF, 0xFE, 0x03, 0xEA];
    comment.extend([b'x'; 1000]);
    input.splice(2..2, comment);
    let path = dir.file("a.jpg", &input);
    let mut panel = Panel::cloud("k");
    panel.drop(&[&path]);
    panel.work();
    let up = panel.requests().remove(0).0;
    panel.answer(up, 201, &[("Location", OUTPUT)], &[]);
    let mut closed = photo[..310_000].to_vec();
    closed.extend([0xFF, 0xD9]);
    for body in [&photo[..310_000], &closed] {
        let request = panel.requests().remove(0).0;
        panel.answer(request, 200, &[], body);
        assert_eq!(panel.said(0), "失败：Tinify 回传的文件不完整或无法解码");
        panel.press(0, "retry");
    }
    let request = panel.requests().remove(0).0;
    panel.answer(request, 200, &[], &photo);
    assert_eq!(dir.read("a.min.jpg"), photo);
}

#[test]
fn tinify_s_refusals_are_explained_and_tried_again_where_it_helps() {
    let dir = Folder::new();
    let paths = [1, 2, 3, 4, 5].map(|i| dir.file(&format!("{i}.png"), &picture()));
    let mut panel = Panel::cloud("k");
    panel.drop(&paths.each_ref().map(PathBuf::as_path));
    panel.work();
    let up: Vec<RequestId> = panel.requests().iter().map(|r| r.0).collect();
    panel.answer(up[0], 401, &[], b"{}");
    panel.answer(up[1], 429, &[], &[]);
    let (request, outcome) = (up[2], HttpOutcome::Unreachable);
    panel.tell(ToPlugin::Http { request, outcome }, &[]);
    panel.answer(up[3], 415, &[], &[]);
    panel.answer(up[4], 201, &[("Location", OUTPUT)], &[]);
    let down = panel.requests().remove(0).0;
    panel.answer(down, 404, &[], &[]);
    let said = [
        "Tinify API 密钥无效",
        "Tinify 本月额度已用完，或请求太快",
        "连不上 Tinify",
        "Tinify 不支持这种图片",
        "Tinify 的下载地址已过期",
    ];
    for (i, why) in said.iter().enumerate() {
        assert_eq!(panel.said(i), format!("失败：{why}"));
        assert_eq!(panel.buttons(i).contains(&"retry"), i != 3);
    }
    // An address that expired: the whole way again.
    panel.press(4, "retry");
    panel.work();
    assert_eq!(panel.requests()[0].1, Method::Post);
}

/// Regression: the settings in force when the bytes arrived were used, so that a picture dropped for this computer was
/// uploaded.
#[test]
fn where_a_picture_goes_is_fixed_when_it_is_added() {
    let dir = Folder::new();
    let (a, b) = (dir.file("a.png", &picture()), dir.file("b.png", &picture()));
    let mut panel = Panel::cloud("k");
    panel.click("local");
    panel.drop(&[&a]);
    panel.click("cloud");
    panel.drop(&[&b]);
    panel.click("local");
    let said = panel.text("place-meaning");
    assert!(said.contains("1 张仍在和 Tinify 往来"), "{said}");
    panel.work();
    let requests = panel.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(dir.names(), ["a.min.png", "a.png", "b.png"]);
    // What is tried again goes where the settings now say, and the button says so.
    panel.answer(requests[0].0, 503, &[], &[]);
    assert_eq!(panel.rows()[1].buttons[0].label, "改在本机压缩");
    panel.press(1, "retry");
    panel.work();
    assert!(panel.requests().is_empty());
    assert_eq!(dir.names().len(), 4);
    panel.click("cloud");
    assert_eq!(panel.text("redo"), "上传到 Tinify 重做 2 张");
}

#[test]
fn only_so_many_pictures_are_on_their_way_to_tinify() {
    let dir = Folder::new();
    let paths: Vec<PathBuf> = (0..MAX_ON_WAY + 2)
        .map(|i| dir.file(&format!("{i}.png"), &picture()))
        .collect();
    let mut panel = Panel::cloud("k");
    panel.drop(&paths.iter().map(PathBuf::as_path).collect::<Vec<_>>());
    panel.work();
    let up = panel.requests();
    assert_eq!(up.len(), MAX_ON_WAY);
    panel.answer(up[0].0, 201, &[("Location", OUTPUT)], &[]);
    let down = panel.requests();
    assert_eq!(
        (down.len(), down[0].1),
        (1, Method::Get),
        "still on its way"
    );
    panel.answer(down[0].0, 200, &[], &small_picture());
    let next = panel.requests();
    assert_eq!((next.len(), next[0].1), (1, Method::Post));
}

#[test]
fn the_settings_and_the_key_are_there_the_next_time() {
    let mut panel = Panel::open();
    panel.click("smaller");
    let (request, _) = panel.record().expect("saved");
    panel.click("cloud");
    let (last, _) = panel.record().expect("at once: it may be closed now");
    for request in [request, last] {
        let outcome = SaveOutcome::Saved;
        panel.tell(ToPlugin::Saved { request, outcome }, &[]);
        assert!(panel.record().is_none(), "nothing is left");
    }
    for value in ["s", "se", "sec"] {
        let (id, value) = ("key".into(), value.into());
        panel.event(Event::Changed { id, value });
        assert!(panel.record().is_none(), "not each letter");
    }
    panel.input("200k");
    let (id, value) = ("key".into(), " secret ".into());
    panel.event(Event::Submitted { id, value });
    let (request, record) = panel.record().expect("save requested");
    let shown = serde_json::to_string(&panel.tree).unwrap();
    assert!(!shown.contains("secret"), "the key is not on the panel");
    assert_eq!(panel.text("key-state"), "密钥已设置，尚未确认保存");
    panel.tell(
        ToPlugin::Saved {
            request,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    assert_eq!(panel.text("key-state"), "密钥已加密保存在这台电脑");

    let size = record.len() as u64;
    let mut panel = Panel::open_with(Some(RecordOutcome::Data { size }), &record);
    assert!(panel.record().is_none(), "nothing changed");
    assert_eq!(panel.text("cloud"), "● Tinify 云端");
    assert!(panel.tree.find("key").is_none());
    assert_eq!(panel.text("key-state"), "密钥已加密保存在这台电脑");
    panel.click("local");
    assert_eq!(panel.text("smaller"), "● 更小");
    assert!(
        panel.text("limits").starts_with("可以在"),
        "a task's limits end with it"
    );
    panel.click("cloud");
    panel.out.clear();
    panel.click("change_key");
    assert!(panel.tree.find("key").is_some());
}

#[test]
fn a_failed_key_save_never_claims_the_new_key_was_saved() {
    let mut panel = Panel::open();
    panel.click("cloud");
    let (request, _) = panel.record().unwrap();
    panel.event(Event::Submitted {
        id: "key".into(),
        value: "new".into(),
    });
    panel.tell(
        ToPlugin::Saved {
            request,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    let (request, _) = panel.record().unwrap();
    assert_eq!(panel.text("key-state"), "密钥已设置，尚未确认保存");
    panel.tell(
        ToPlugin::Saved {
            request,
            outcome: SaveOutcome::Failed,
        },
        &[],
    );
    assert_eq!(panel.text("key-state"), "密钥已设置，尚未确认保存");
    assert!(panel.notices()[0].0.starts_with("设置没有保存"));
    assert!(panel.record().is_none());
}

#[test]
fn without_a_record_the_settings_hold_until_the_panel_closes() {
    for record in [None, Some(RecordOutcome::Failed)] {
        let mut panel = Panel::open_with(record, &[]);
        panel.click("cloud");
        let (id, value) = ("key".into(), "k".into());
        panel.event(Event::Submitted { id, value });
        assert!(panel.record().is_none());
        assert_eq!(panel.text("key-state"), "密钥只用到面板关闭为止");
    }
    let mut panel = Panel::open();
    panel.click("smaller");
    let (request, _) = panel.record().unwrap();
    let outcome = SaveOutcome::Failed;
    panel.tell(ToPlugin::Saved { request, outcome }, &[]);
    assert_eq!(panel.out.len(), 1, "said once, and not tried over and over");
    assert!(panel.notices()[0].0.starts_with("设置没有保存"));
}

#[test]
fn a_key_no_header_can_carry_uploads_nothing() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::open();
    panel.click("cloud");
    let (id, value) = ("key".into(), "密钥".into());
    panel.event(Event::Submitted { id, value });
    assert_eq!(panel.notices()[0].1, Loud::Warning);
    assert!(panel.text("place-meaning").contains("不会上传"));
    panel.drop(&[&path]);
    panel.work();
    assert!(panel.requests().is_empty());
    assert_eq!(dir.names(), ["a.min.png", "a.png"]);
}

#[test]
fn another_key_does_not_show_the_count_of_the_one_before() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut panel = Panel::cloud("one");
    panel.drop(&[&path]);
    panel.work();
    let request = panel.requests().remove(0).0;
    panel.click("change_key");
    let (id, value) = ("key".into(), "two".into());
    panel.event(Event::Submitted { id, value });
    panel.answer(request, 429, &[("Compression-Count", "500")], &[]);
    assert_eq!(panel.text("key-state"), "密钥已设置，尚未确认保存");
}

/// Under a FinalTools that has a page for the settings, which is open: its last answer is the page.
struct Sheet {
    panel: Panel,
    page: Page,
}

impl Sheet {
    fn open(record: Option<RecordOutcome>, bytes: &[u8]) -> Sheet {
        let mut panel = Panel::open();
        panel.plugin.apart = |_| true;
        panel.tell(ToPlugin::Close, &[]);
        panel.out.clear();
        let mut sheet = Sheet {
            panel,
            page: Page::new(),
        };
        sheet.tell(ToPlugin::SettingsOpen { session: 1, record }, bytes);
        sheet
    }

    fn tell(&mut self, message: ToPlugin, bytes: &[u8]) {
        self.panel.tell(message, bytes);
        for (message, payload) in std::mem::take(&mut self.panel.out) {
            match message {
                FromPlugin::Settings { page, .. } => {
                    assert_eq!(page.check(payload.len()), Ok(()));
                    self.page = *page;
                }
                message => self.panel.out.push((message, payload)),
            }
        }
    }

    fn set(&mut self, id: &str, value: Value) {
        assert!(self.page.takes(id, &value), "{id}");
        let (session, id) = (1, id.into());
        self.tell(ToPlugin::Set { session, id, value }, &[]);
    }

    fn open_panel(&mut self, bytes: &[u8]) {
        let size = bytes.len() as u64;
        let open = ToPlugin::Open {
            api: 2,
            record: Some(RecordOutcome::Data { size }),
            app: None,
            account: None,
            answer: None,
        };
        self.tell(open, bytes);
    }

    fn detail(&self, id: &str) -> &str {
        &self.page.row(id).unwrap().detail
    }
}

#[test]
fn the_settings_are_kept_without_a_panel() {
    let mut sheet = Sheet::open(Some(RecordOutcome::Empty), &[]);
    assert!(!sheet.page.takes("key", &Value::Text("k".into())), "off");
    sheet.set("place", Value::Chosen("replace".into()));
    let (request, _) = sheet.panel.record().expect("saved");
    let saved = |request| ToPlugin::Saved {
        request,
        outcome: SaveOutcome::Saved,
    };
    sheet.tell(saved(request), &[]);
    sheet.set("cloud", Value::On(true));
    assert!(sheet.detail("cloud").contains("不会上传"));
    sheet.set("key", Value::Text("密钥".into()));
    assert!(sheet.page.trouble.as_ref().unwrap().text.contains("不像"));
    sheet.set("key", Value::Text(" k3y ".into()));
    let row = &sheet.page.row("key").unwrap().kind;
    assert!(matches!(row, Row::Secret { filled: true, .. }));
    assert!(!serde_json::to_string(&sheet.page).unwrap().contains("k3y"));
    // Closed before the host said that it has the one before.
    sheet.tell(ToPlugin::SettingsClose { session: 1 }, &[]);
    let out = std::mem::take(&mut sheet.panel.out).into_iter();
    let saves = out.filter(|(m, _)| matches!(m, FromPlugin::Save { .. }));
    let mut records = saves.map(|(_, record)| crate::settings::Settings::decode(&record));
    let kept = records.next_back().expect("saved");
    assert_eq!((kept.replace, kept.cloud, &*kept.key), (true, true, "k3y"));
    assert!(sheet.panel.plugin.shared.lock().settings.key.is_empty());
}

#[test]
fn a_panel_beside_the_settings_does_what_they_say() {
    let dir = Folder::new();
    let path = dir.file("a.png", &picture());
    let mut sheet = Sheet::open(Some(RecordOutcome::Empty), &[]);
    sheet.set("cloud", Value::On(true));
    sheet.set("key", Value::Text("secret".into()));
    // The record that comes with it is older.
    sheet.open_panel(br#"{"level":"smaller"}"#);
    for gone in ["cloud", "local", "beside", "replace", "key", "change_key"] {
        assert!(sheet.panel.tree.find(gone).is_none(), "{gone}");
    }
    assert!(sheet.panel.text("place-meaning").contains("我的扩展"));
    sheet.panel.drop(&[&path]);
    sheet.panel.work();
    let mut requests = sheet.panel.requests();
    assert_eq!(requests.len(), 1, "to Tinify");
    let count = [("Compression-Count", "7")];
    sheet.panel.answer(requests.remove(0).0, 429, &count, &[]);
    sheet.tell(ToPlugin::Input { text: "".into() }, &[]);
    assert!(sheet.detail("key").contains("本月已用 7 次"), "at once");
    sheet.set("cloud", Value::On(false));
    assert!(sheet.panel.tree.find("smaller").is_some());
    sheet.panel.click("lossless");
    // Either is closed without taking the other's away.
    sheet.tell(ToPlugin::Close, &[]);
    sheet.set("place", Value::Chosen("replace".into()));
    let state = sheet.panel.plugin.shared.lock();
    assert_eq!(state.settings.level, crate::settings::Level::Lossless);
    assert!(state.settings.replace && !state.settings.key.is_empty());
}

#[test]
fn a_panel_alone_has_no_settings_either_when_they_have_a_page() {
    let mut sheet = Sheet::open(Some(RecordOutcome::Empty), &[]);
    sheet.tell(ToPlugin::SettingsClose { session: 1 }, &[]);
    // The second one as well, over what the first one left.
    for _ in 0..2 {
        sheet.open_panel(b"{}");
        for gone in ["cloud", "local", "beside", "replace", "key", "change_key"] {
            assert!(sheet.panel.tree.find(gone).is_none(), "{gone}");
        }
        assert!(sheet.panel.text("place-meaning").contains("我的扩展"));
        sheet.tell(ToPlugin::Close, &[]);
    }
}

/// Everything a panel and its settings can say, on a panel whose text is in both.
#[test]
fn all_of_it_is_in_english_too() {
    lang::with(lang::Lang::En, || {
        let dir = Folder::new();
        let bin = Folder::new();
        let good = dir.file("a.png", &picture());
        let bad = dir.file("b.png", b"no picture");
        let small = dir.file("c.webp", &testdata("photo.webp"));
        let mut panel = Panel::open();
        *panel.desk.bin.lock().unwrap() = Some(bin.0.clone());
        let is_english = |panel: &Panel| {
            let shown = format!("{:?}", panel.tree);
            assert!(!lang::has_chinese(&shown), "{shown}");
        };
        is_english(&panel);
        for text in ["200k 1920px 70", "200k what", ""] {
            panel.input(text);
            is_english(&panel);
        }
        panel.input("200k");
        assert_eq!(panel.text("limits"), "Up to 200 KB each");
        panel.input("200k what");
        assert!(panel
            .text("limits")
            .starts_with("Up to 200 KB each. “what” isn’t a limit."));
        panel.input("");
        panel.click("lossless");
        panel.drop(&[&good, &bad, &small]);
        is_english(&panel);
        panel.work();
        is_english(&panel);
        let summary = panel.text("summary").to_string();
        assert!(summary.starts_with("1 image saved: "), "{summary}");
        assert!(summary.ends_with(" smaller · 1 already small enough · 1 failed"));
        assert_eq!(
            panel.said(1),
            "Failed: This isn’t a PNG, JPG, or WebP image."
        );
        assert_eq!(panel.text("copy"), "Copy 1 Result");
        panel.press(0, "look");
        is_english(&panel);
        panel.work();
        is_english(&panel);
        panel.click("replace");
        assert_eq!(panel.text("redo"), "Redo 1 Image with New Settings");
        panel.click("redo");
        panel.work();
        is_english(&panel);
        assert!(panel.said(0).ends_with(" · Replaced the original"));
        panel.click("cloud");
        is_english(&panel);
        panel.click("copy");
        *panel.desk.files.lock().unwrap() = vec![dir.file("d.txt", b""), dir.0.join("gone.png")];
        panel.click("paste");
        panel.work();
        let notices = panel.notices().into_iter().map(|n| n.0);
        let expected = [
            "1 file copied and ready to paste",
            "Couldn’t add 1 item. Only PNG, JPG, and WebP images are supported",
            "Couldn’t add 1 image. The file is missing or can’t be opened",
        ];
        assert_eq!(notices.collect::<Vec<_>>(), expected);

        let mut sheet = Sheet::open(Some(RecordOutcome::Empty), &[]);
        for set in [
            ("place", Value::Chosen("replace".into())),
            ("cloud", Value::On(true)),
            ("key", Value::Text("密钥".into())),
            ("key", Value::Text("k3y".into())),
        ] {
            sheet.set(set.0, set.1);
            let shown = format!("{:?}", sheet.page);
            assert!(!lang::has_chinese(&shown), "{shown}");
        }
        sheet.open_panel(&[]);
        is_english(&sheet.panel);
    });
}

/// Regression: why a picture failed, and what there was to know of a result, stayed in the language it was said in.
#[test]
fn what_became_of_a_picture_is_in_another_language_too() {
    let dir = Folder::new();
    let paths = [1, 2, 3].map(|i| dir.file(&format!("{i}.png"), &picture()));
    let bad = dir.file("bad.png", b"no picture");
    let mut panel = Panel::cloud("k");
    panel.drop(&[&paths[0], &paths[1], &bad]);
    panel.work();
    let up: Vec<RequestId> = panel.requests().iter().map(|r| r.0).collect();
    panel.answer(up[0], 400, &[], br#"{"message":"Too odd"}"#);
    let (request, outcome) = (up[1], HttpOutcome::Unreachable);
    panel.tell(ToPlugin::Http { request, outcome }, &[]);
    // The original cannot go to the recycle bin.
    panel.click("local");
    panel.click("replace");
    panel.drop(&[&paths[2]]);
    panel.work();
    assert_eq!(panel.said(0), "失败：Tinify 不接受这个文件（Too odd）");
    assert!(panel.said(3).ends_with("原图不能移到回收站，没有替换"));
    lang::with(lang::Lang::En, || {
        // The tree is the one that is sent when FinalTools tells of another language.
        panel.tree = panel.plugin.shared.lock().tree();
        for (i, said) in [
            "Failed: Tinify didn’t accept this file: Too odd",
            "Failed: Couldn’t connect to Tinify.",
            "Failed: This isn’t a PNG, JPG, or WebP image.",
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(panel.said(i), *said);
        }
        let kept = panel.said(3);
        let why = "The original can’t be moved to the Recycle Bin, so it wasn’t replaced";
        assert!(kept.ends_with(why), "{kept}");
    });
}

/// It is asked for and told as it is: to whom the key goes.
#[test]
fn the_page_says_that_tinify_gets_the_key() {
    let sheet = Sheet::open(Some(RecordOutcome::Empty), &[]);
    lang::with(lang::Lang::En, || {
        let page = crate::page::page(&sheet.panel.plugin.shared.lock());
        let said = format!("{page:?}");
        assert!(said.contains("is sent to Tinify to sign in"), "{said}");
        assert!(!said.contains("stays on this PC"));
    });
}

#[test]
fn settings_that_cannot_be_kept_are_not_changed() {
    let mut sheet = Sheet::open(Some(RecordOutcome::Failed), &[]);
    sheet.set("place", Value::Chosen("replace".into()));
    assert!(sheet.page.trouble.is_some() && sheet.panel.record().is_none());
    assert!(!sheet.panel.plugin.shared.lock().settings.replace);
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    use ft_plugin_run::shots::{sample, Shots};
    let Some(mut shots) = Shots::of("tinyimg") else {
        return;
    };
    let dir = Folder::new();
    let files = [
        dir.file(lang::tr!("旋钮.jpg", "Knob.jpg"), &sample("made-1.jpg")),
        dir.file(lang::tr!("唱片.jpg", "Record.jpg"), &sample("made-2.jpg")),
        dir.file(
            lang::tr!("网页截图.png", "Web Screenshot.png"),
            &testdata("screenshot.png"),
        ),
        dir.file(
            lang::tr!("风景.jpg", "Landscape.jpg"),
            &testdata("photo.jpg"),
        ),
    ];
    let mut panel = Panel::open();
    panel.drop(&files.each_ref().map(|f| f.as_path()));
    panel.work();
    let mut shoot = |panel: &mut Panel, name| {
        shots.take(std::mem::take(&mut panel.out));
        let tree = panel.tree.clone();
        shots.take([(FromPlugin::Ui { tree }, vec![])]);
        shots.save(name, "");
    };
    shoot(&mut panel, "done");
    panel.press(0, "look");
    panel.work();
    shoot(&mut panel, "compare");
}

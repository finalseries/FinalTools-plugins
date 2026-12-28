//! What a file may take: time, memory, and nothing at all of what it has no business with.
#![cfg(windows)]

mod common;

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::make::{mark, plain, Doc, Lock, PASSWORD};
use common::{open, Folder, Not, Pdf, SOON};
use preview_pdf::part::{unlock, Draw, Lost, Page, Said};
use safe_read::Failed;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;
use windows::Win32::System::Memory::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::DeviceIoControl;

/// One after another: what is measured is one's own.
static ONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The process that reads now.
struct Worker(HANDLE);

impl Worker {
    fn now() -> Worker {
        // SAFETY: the structure says how long it is, and the snapshot is closed.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..PROCESSENTRY32W::default()
            };
            let mut found = Vec::new();
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                if entry.th32ParentProcessID == std::process::id() {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            CloseHandle(snapshot).unwrap();
            assert_eq!(found.len(), 1);
            let rights = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
            Worker(OpenProcess(rights, false, found[0]).unwrap())
        }
    }

    /// The most memory it ever had to itself.
    fn most(&self) -> u64 {
        let mut how = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of_val(&how) as u32;
        // SAFETY: the length goes along.
        unsafe { GetProcessMemoryInfo(self.0, (&raw mut how).cast(), size) }.unwrap();
        how.PeakPagefileUsage as u64
    }

    /// Bytes it read, and bytes it wrote.
    fn moved(&self) -> (u64, u64) {
        let mut how = IO_COUNTERS::default();
        // SAFETY: it is there to be written to.
        unsafe { GetProcessIoCounters(self.0, &mut how) }.unwrap();
        (how.ReadTransferCount, how.WriteTransferCount)
    }

    /// How often that is in what it can write to. What is looked for is said in another way, not to be found itself.
    fn has(&self, hidden: &[u8]) -> usize {
        let (mut at, mut count) = (0_usize, 0);
        let mut info = MEMORY_BASIC_INFORMATION::default();
        let size = size_of_val(&info);
        // SAFETY: what is read is copied to where there is room for it, and what cannot be read is left out.
        while unsafe { VirtualQueryEx(self.0, Some(at as *const _), &mut info, size) } == size {
            let is_there = info.State == MEM_COMMIT && info.Type == MEM_PRIVATE;
            if is_there && info.Protect == PAGE_READWRITE {
                let mut bytes = vec![0; info.RegionSize];
                let mut got = 0;
                let to = bytes.as_mut_ptr().cast();
                let from = info.BaseAddress;
                // SAFETY: as above.
                let _ = unsafe { ReadProcessMemory(self.0, from, to, bytes.len(), Some(&mut got)) };
                let is_it = |w: &&[u8]| w.iter().zip(hidden).all(|(a, b)| a ^ 0x55 == *b);
                count += bytes[..got].windows(hidden.len()).filter(is_it).count();
            }
            at = info.BaseAddress as usize + info.RegionSize;
        }
        count
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // SAFETY: it is this one's own, and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[test]
fn a_page_that_never_ends_is_given_up_and_the_others_are_there() {
    let _one = alone();
    let folder = Folder::new();
    let mut doc = Doc::new();
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 600 850]";
    let mut last = doc.stream(form, b"0 0 1 rg 10 10 5 5 re f");
    for _ in 0..9 {
        let used = format!("{form} /Resources <</XObject <</X {last} 0 R>>>>");
        last = doc.stream(&used, &b"/X Do ".repeat(10));
    }
    let used = format!("/XObject <</X {last} 0 R>>");
    let all = [
        (mark(1), "", ""),
        (b"/X Do".to_vec(), "", &used[..]),
        (mark(3), "", ""),
    ];
    let (_, root) = doc.pages(&all, "");
    doc.lock = None;
    let pdf = open(&folder.file("endless.pdf", doc.save(root)));
    assert_eq!(pdf.page(1).unwrap().number(), 1);
    let began = Instant::now();
    assert_eq!(pdf.page(2).err(), Some(Not::Failed(Failed::Late)));
    let took = began.elapsed().as_secs_f32();
    assert!((7.0..12.0).contains(&took), "{took}");
    assert_eq!(pdf.page(3).unwrap().number(), 3);
    assert_eq!(pdf.book.is_over(), None);
}

#[test]
fn a_locked_file_goes_on_after_a_page_that_takes_too_much() {
    let _one = alone();
    let folder = Folder::new();
    let mut doc = Doc::new();
    doc.lock = Some(Lock::New256);
    // Just not too much by what it says itself.
    let row = vec![90; 6_000 * 3];
    let content: Vec<u8> = row
        .iter()
        .copied()
        .cycle()
        .take(row.len() * 6_000)
        .collect();
    let picture = doc.stream(
        "/Type /XObject /Subtype /Image /Width 6000 /Height 6000 /BitsPerComponent 8 \
         /ColorSpace /DeviceRGB",
        &content,
    );
    drop(content);
    let used = format!("/XObject <</X {picture} 0 R>>");
    let draws = b"q 500 0 0 500 50 50 cm /X Do Q".to_vec();
    let all = [(mark(1), "", ""), (draws, "", &used[..]), (mark(3), "", "")];
    let (_, root) = doc.pages(&all, "");
    let pdf = open(&folder.file("large.pdf", doc.save(root)));
    pdf.ask(unlock(PASSWORD), SOON).unwrap().unwrap();
    let page = pdf.page(2);
    println!("{:?}", page.as_ref().err());
    assert!(page.is_ok() || page.err() == Some(Not::Failed(Failed::Memory)));
    assert_eq!(pdf.page(3).unwrap().number(), 3);
    assert_eq!(pdf.page(1).unwrap().number(), 1);
}

/// Pages with a picture of 10 MB each, which are zeros that take no room on the disk. How long the file is.
fn sparse(path: &Path, pages: u32) -> u64 {
    let mut file = File::create(path).unwrap();
    let handle = HANDLE(file.as_raw_handle());
    // SAFETY: the handle is the file's, and nothing goes along.
    unsafe { DeviceIoControl(handle, FSCTL_SET_SPARSE, None, 0, None, 0, None, None) }.unwrap();
    let (side, mut places) = (1_860_u64, Vec::new());
    let mut put = |file: &mut File, text: &str| {
        places.push(file.stream_position().unwrap());
        write!(file, "{} 0 obj\n{text}", places.len()).unwrap();
    };
    file.write_all(b"%PDF-1.7\n").unwrap();
    put(&mut file, "<</Type /Catalog /Pages 2 0 R>>\nendobj\n");
    let kids: String = (0..pages).map(|n| format!("{} 0 R ", 3 + n * 3)).collect();
    let tree = format!("<</Type /Pages /Count {pages} /Kids [{kids}]>>\nendobj\n");
    put(&mut file, &tree);
    for n in 0..pages {
        let page = 3 + n * 3;
        let what = format!(
            "<</Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents {} 0 R \
             /Resources <</XObject <</X {} 0 R>>>>>>\nendobj\n",
            page + 1,
            page + 2
        );
        put(&mut file, &what);
        let draws = [&b"q 400 0 0 400 100 300 cm /X Do Q\n"[..], &mark(n + 1)].concat();
        let draws = String::from_utf8(draws).unwrap();
        let what = format!(
            "<</Length {}>>\nstream\n{draws}\nendstream\nendobj\n",
            draws.len()
        );
        put(&mut file, &what);
        let long = side * side * 3;
        let what = format!(
            "<</Type /XObject /Subtype /Image /Width {side} /Height {side} /BitsPerComponent 8 \
             /ColorSpace /DeviceRGB /Length {long}>>\nstream\n"
        );
        put(&mut file, &what);
        file.seek(SeekFrom::Current(long as i64)).unwrap();
        file.write_all(b"\nendstream\nendobj\n").unwrap();
    }
    let table = file.stream_position().unwrap();
    write!(file, "xref\n0 {}\n0000000000 65535 f \n", places.len() + 1).unwrap();
    for at in &places {
        writeln!(file, "{at:010} 00000 n ").unwrap();
    }
    let size = places.len() + 1;
    write!(
        file,
        "trailer\n<</Size {size} /Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n"
    )
    .unwrap();
    file.metadata().unwrap().len()
}

#[test]
fn of_three_gigabytes_only_what_is_seen_is_read() {
    let _one = alone();
    let folder = Folder::new();
    let path = folder.0.join("huge.pdf");
    let size = sparse(&path, 320);
    assert!(size > 3 << 30, "{size}");
    let began = Instant::now();
    let pdf = open(&path);
    let first = pdf.page(1).unwrap();
    println!("the first page after {:?}", began.elapsed());
    assert_eq!((first.number(), first.dot(300, 300)), (1, [0; 3]));
    let worker = Worker::now();
    let (read, _) = worker.moved();
    println!(
        "read {} KB, at most {} MB in memory",
        read >> 10,
        worker.most() >> 20
    );
    // It was between 36 and 42: a picture of 10 is read more than once, and not always as much ahead.
    assert!(read < 64 << 20, "{read}");
    let mut after = 0;
    for n in 0..60 {
        let number = 320 - n * 5;
        assert_eq!(pdf.page(number).unwrap().number(), number);
        if n == 10 {
            after = worker.most();
        }
    }
    println!(
        "after 60 pages {} MB, after 10 of them {} MB",
        worker.most() >> 20,
        after >> 20
    );
    assert!(worker.most() < after + (30 << 20) && worker.most() < 256 << 20);
    drop((pdf, worker));
    // The same without its end: what is in the first 256 MB is there soon.
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(size - 60_000)
        .unwrap();
    let began = Instant::now();
    let pdf = open(&path);
    assert_eq!(pdf.page(1).unwrap().number(), 1);
    println!("cut off, the first page after {:?}", began.elapsed());
    assert!(began.elapsed() < Duration::from_secs(10));
    // The way to all pages is there, and most of them were not looked for.
    let there = pdf
        .all()
        .iter()
        .filter(|p| matches!(p, Page::Size(..)))
        .count();
    assert!((20..30).contains(&there), "{there}");
    let about = pdf.about();
    assert!(about.is_damaged && about.total == Some(320));
}

#[test]
fn a_file_is_nobodys_while_it_is_seen_and_ends_with_it() {
    let _one = alone();
    let folder = Folder::new();
    for how in ["removed", "moved", "written"] {
        let path = folder.file(&format!("{how}.pdf"), plain(500));
        let pdf = open(&path);
        (1..=3).for_each(|n| assert_eq!(pdf.page(n).unwrap().number(), n));
        let began = Instant::now();
        match how {
            "removed" => std::fs::remove_file(&path).unwrap(),
            "moved" => std::fs::rename(&path, folder.0.join("other.pdf")).unwrap(),
            _ => std::fs::write(&path, plain(300)).unwrap(),
        }
        // Another one may be there at once.
        std::fs::write(&path, plain(7)).unwrap();
        assert!(began.elapsed() < Duration::from_secs(2), "{how}");
        pdf.shown.until(|view| view.gone || view.changed);
        assert_eq!(gone(&pdf, 200), None, "{how}");
        drop(pdf);
        assert_eq!(open(&path).all().len(), 7);
    }
}

fn gone(pdf: &Pdf, number: u32) -> Option<Said> {
    let ask = Draw::all(number - 1, (300, 400)).ask();
    pdf.ask(ask, SOON).map(|answer| answer.unwrap().1)
}

/// What acts by itself, and what is somewhere else.
#[test]
fn nothing_is_done_connected_to_or_written() {
    let _one = alone();
    let folder = Folder::new();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let to = format!("http://{}", server.local_addr().unwrap());
    let mut doc = Doc::new();
    let script = doc.add(format!(
        "<</S /JavaScript /JS (app.launchURL\\(\"{to}\"\\);)>>"
    ));
    let send = doc.add(format!("<</S /SubmitForm /F <</FS /URL /F ({to}/form)>>>>"));
    let far = doc.add(format!(
        "<</Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
         /ColorSpace /DeviceRGB /F <</FS /URL /F ({to}/picture)>> /Length 0>>\nstream\n\nendstream"
    ));
    let link = doc.add(format!(
        "<</Type /Annot /Subtype /Link /Rect [60 440 260 464] /A <</S /URI /URI ({to}/link)>>>>"
    ));
    let start = doc.add(
        "<</Type /Annot /Subtype /Link /Rect [60 400 260 424] /A <</S /Launch /F (calc.exe)>>>>",
    );
    let page = format!("/Annots [{link} 0 R {start} 0 R] /AA <</O {script} 0 R /C {send} 0 R>>");
    let used = format!("/XObject <</X {far} 0 R>>");
    let mut content = b"q 50 0 0 50 300 400 cm /X Do Q ".to_vec();
    content.extend(mark(1));
    let catalog = format!(
        "/OpenAction {script} 0 R /AA <</WC {script} 0 R>> \
         /Names <</JavaScript <</Names [(a) {script} 0 R]>>>>"
    );
    let all = [(content, &page[..], &used[..]), (mark(2), "", "")];
    let (_, root) = doc.pages(&all, &catalog);
    let pdf = open(&folder.file("active.pdf", doc.save(root)));
    let first = pdf.page(1).unwrap();
    // Something of it is not there, and that is said.
    assert!(first.number() == 1 && first.drawn.is_unsure);
    assert_eq!(pdf.page(2).unwrap().number(), 2);
    std::thread::sleep(Duration::from_secs(1));
    let (_, written) = Worker::now().moved();
    // Two pictures, and a few words.
    let dots = 2 * 300 * 400 * 4;
    assert!((dots..dots + (64 << 10)).contains(&written), "{written}");
    let came = server.accept().map(|_| ()).map_err(|e| e.kind());
    assert_eq!(came, Err(std::io::ErrorKind::WouldBlock));
}

#[test]
fn a_password_is_nowhere_once_it_was_used() {
    let _one = alone();
    let folder = Folder::new();
    let mut doc = Doc::new();
    doc.lock = Some(Lock::New256);
    let root = doc.marked(3);
    let pdf = open(&folder.file("locked.pdf", doc.save(root)));
    let hidden: Vec<u8> = PASSWORD.bytes().map(|b| b ^ 0x55).collect();
    let wide: Vec<u8> = PASSWORD
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .map(|b| b ^ 0x55)
        .collect();
    // It would be found if it were there.
    let known = [b"%PDF-1.7", &b"/Type /P"[..]].concat();
    let worker = Worker::now();
    assert_eq!(worker.has(&hidden), 0);
    pdf.ask(unlock(PASSWORD), SOON).unwrap().unwrap();
    assert_eq!(pdf.page(3).unwrap().number(), 3);
    let shown: Vec<u8> = known[8..].iter().map(|b| b ^ 0x55).collect();
    assert!(worker.has(&shown) > 0);
    assert_eq!((worker.has(&hidden), worker.has(&wide)), (0, 0));
    drop(pdf);
    // SAFETY: this one is there for good.
    let own =
        Worker(unsafe { OpenProcess(PROCESS_ALL_ACCESS, false, std::process::id()) }.unwrap());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!((own.has(&hidden), own.has(&wide)), (0, 0));
}

/// Not only a page is large: what is seen of one that is has to come soon as well.
#[test]
fn what_is_too_much_at_once_is_not_made() {
    let _one = alone();
    let folder = Folder::new();
    let pdf = open(&folder.file("a.pdf", plain(3)));
    let much = Draw::all(1, (6_000, 8_000));
    assert_eq!(pdf.draw(much).err(), Some(Not::Lost(Lost::Damaged)));
    let all = Draw::all(1, (4_200, 5_600));
    assert_eq!(pdf.draw(all).unwrap().number(), 2);
    println!("at most {} MB in memory", Worker::now().most() >> 20);
}

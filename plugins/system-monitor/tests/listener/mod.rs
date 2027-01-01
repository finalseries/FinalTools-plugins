//! What a program asks of Windows about the keyboard, heard by a debugger from its start on: it stops at the ways to be told
//! of every key, notes with what they are called, and lets them go on. The processes it starts are heard as well.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use windows::core::{s, w};
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::Debug::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    OpenProcess, ResumeThread, SuspendThread, PROCESS_SET_INFORMATION,
};
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Page and number of a keyboard, and of what has only numbers.
const KEYBOARDS: [(u16, u16); 2] = [(1, 6), (1, 7)];

#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// Of this kind, for one thread, or for all when that is 0.
    Hook {
        process: u32,
        kind: i32,
        thread: u32,
    },
    Raw {
        process: u32,
        device: (u16, u16),
        flags: u32,
    },
}

impl Asked {
    /// Of all programs. Those of one thread alone are this program's own.
    pub fn is_hook_of_the_keyboard(&self) -> bool {
        let kinds = [WH_KEYBOARD, WH_KEYBOARD_LL, WH_GETMESSAGE, WH_JOURNALRECORD];
        matches!(self, Asked::Hook { kind, thread: 0, .. } if kinds.iter().any(|k| k.0 == *kind))
    }

    /// Also while the person is at another program.
    pub fn is_keyboard_from_afar(&self) -> bool {
        let Asked::Raw { device, flags, .. } = self else {
            return false;
        };
        let flags = RAWINPUTDEVICE_FLAGS(*flags);
        let of_all = *device == (1, 0) && flags.contains(RIDEV_PAGEONLY);
        (of_all || KEYBOARDS.contains(device))
            && (flags.contains(RIDEV_INPUTSINK) || flags.contains(RIDEV_EXINPUTSINK))
    }
}

pub struct Listener {
    is_over: Arc<AtomicBool>,
    thread: Option<JoinHandle<Heard>>,
}

pub struct Heard {
    pub asked: Vec<Asked>,
    /// The processes in which it stopped at all the ways, from before they could go any of them.
    pub processes: Vec<u32>,
}

/// Whoever begins with a process that runs already hears nothing of those it starts, unless this is asked for.
fn hears_below(process: u32) {
    windows::core::link!("ntdll.dll" "system" fn NtSetInformationProcess(process: HANDLE, class: i32, from: *const u32, long: u32) -> NTSTATUS);
    const DEBUG_FLAGS: i32 = 31;
    const INHERITED: u32 = 1;
    // SAFETY: a number of the length said that outlives the call; the handle is closed once.
    unsafe {
        let of = OpenProcess(PROCESS_SET_INFORMATION, false, process).unwrap();
        let done = NtSetInformationProcess(of, DEBUG_FLAGS, &INHERITED, 4);
        CloseHandle(of).unwrap();
        done.ok().unwrap();
    }
}

impl Listener {
    /// Hears all from when this returns. Whoever is not to do anything before that has to wait for it.
    pub fn at(process: u32) -> Listener {
        let is_over = Arc::<AtomicBool>::default();
        let own = is_over.clone();
        let (to, begun) = channel();
        // All of it is only for the thread that began it.
        let thread = std::thread::spawn(move || {
            // SAFETY: calls by value.
            unsafe {
                DebugActiveProcess(process).unwrap();
                DebugSetProcessKillOnExit(false).unwrap();
            }
            hears_below(process);
            Debugger::new(to).runs(&own)
        });
        // Before it is waited for, so that it ends also when that takes too long.
        let listener = Listener {
            is_over,
            thread: Some(thread),
        };
        let stops = begun.recv_timeout(Duration::from_secs(20));
        stops.expect("it stops at the ways to the keyboard");
        listener
    }

    pub fn ends(mut self) -> Heard {
        self.is_over.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap()
    }
}

/// However the test ends, the programs are let go.
impl Drop for Listener {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Hook,
    /// The older one, which has no thread and is for the caller's.
    OldHook,
    Raw,
}

/// Windows wants it at such a place.
#[repr(align(16))]
struct Registers(CONTEXT);

struct Debugger {
    /// Where they are, which is the same in all processes, and the first byte there.
    ways: Vec<(usize, u8, Way)>,
    /// Whether it stops at them already.
    processes: HashMap<u32, (HANDLE, bool)>,
    /// Told when it does so in one.
    begun: Sender<()>,
    /// Each with its process.
    threads: HashMap<u32, (HANDLE, u32)>,
    /// Those that do the first step, after which it stops there again.
    steps: HashMap<u32, usize>,
    heard: Heard,
}

impl Debugger {
    fn new(begun: Sender<()>) -> Debugger {
        // SAFETY: the names are written here, and the bytes are those of functions that are there.
        let ways = unsafe {
            let user = GetModuleHandleW(w!("user32.dll")).unwrap();
            let names = [
                (s!("SetWindowsHookExW"), Way::Hook),
                (s!("SetWindowsHookExA"), Way::Hook),
                (s!("SetWindowsHookW"), Way::OldHook),
                (s!("SetWindowsHookA"), Way::OldHook),
                (s!("RegisterRawInputDevices"), Way::Raw),
            ];
            names.map(|(name, way)| {
                let at = GetProcAddress(user, name).unwrap() as usize;
                (at, (at as *const u8).read(), way)
            })
        };
        Debugger {
            ways: ways.into(),
            processes: HashMap::new(),
            begun,
            threads: HashMap::new(),
            steps: HashMap::new(),
            heard: Heard {
                asked: Vec::new(),
                processes: Vec::new(),
            },
        }
    }

    fn runs(mut self, is_over: &AtomicBool) -> Heard {
        let mut event = DEBUG_EVENT::default();
        // None is left alone within a step: that would be its end.
        while !is_over.load(Ordering::Relaxed) || !self.steps.is_empty() {
            // SAFETY: the place outlives the calls, and what is read of it is what Windows says it has.
            unsafe {
                if WaitForDebugEvent(&mut event, 100).is_err() {
                    continue;
                }
                let how = self.hears(&event);
                let _ = ContinueDebugEvent(event.dwProcessId, event.dwThreadId, how);
            }
        }
        for (process, (handle, stops)) in &self.processes {
            if *stops {
                for (at, first, _) in &self.ways {
                    puts(*handle, *at, *first);
                }
            }
            // SAFETY: a call by value.
            let _ = unsafe { DebugActiveProcessStop(*process) };
        }
        self.heard
    }

    /// # Safety
    /// The event is one that Windows has just given.
    unsafe fn hears(&mut self, event: &DEBUG_EVENT) -> NTSTATUS {
        let (process, thread) = (event.dwProcessId, event.dwThreadId);
        match event.dwDebugEventCode {
            CREATE_PROCESS_DEBUG_EVENT => {
                let info = event.u.CreateProcessInfo;
                let _ = CloseHandle(info.hFile);
                self.processes.insert(process, (info.hProcess, false));
                self.threads.insert(thread, (info.hThread, process));
            }
            CREATE_THREAD_DEBUG_EVENT => {
                let of = event.u.CreateThread.hThread;
                self.threads.insert(thread, (of, process));
            }
            EXIT_THREAD_DEBUG_EVENT => {
                self.threads.remove(&thread);
                // Another one of the process can end it in the middle of its step.
                self.stepped(process, thread);
            }
            EXIT_PROCESS_DEBUG_EVENT => {
                self.processes.remove(&process);
                self.threads.retain(|_, (_, of)| *of != process);
                self.steps.remove(&thread);
            }
            LOAD_DLL_DEBUG_EVENT => {
                let _ = CloseHandle(event.u.LoadDll.hFile);
                self.stops_at_them(process);
            }
            EXCEPTION_DEBUG_EVENT => return self.stopped(event),
            _ => {}
        }
        DBG_CONTINUE
    }

    /// As soon as the library is there.
    fn stops_at_them(&mut self, process: u32) {
        let Some((handle, stops)) = self.processes.get_mut(&process) else {
            return;
        };
        if *stops {
            return;
        }
        let is_there = self.ways.iter().all(|(at, first, _)| {
            let mut byte = [0];
            reads(*handle, *at, &mut byte) && byte[0] == *first
        });
        if is_there {
            *stops = true;
            for (at, ..) in &self.ways {
                assert!(puts(*handle, *at, 0xcc));
            }
            self.heard.processes.push(process);
            let _ = self.begun.send(());
        }
    }

    /// That thread's step is over, however it ended: it stops there again, and the others go on. Whether there was one.
    fn stepped(&mut self, process: u32, thread: u32) -> bool {
        let Some(at) = self.steps.remove(&thread) else {
            return false;
        };
        if let Some((handle, _)) = self.processes.get(&process) {
            puts(*handle, at, 0xcc);
        }
        // SAFETY: they are held by this one, and their handles are open.
        self.others(process, thread, |of| unsafe { ResumeThread(of) });
        true
    }

    /// # Safety
    /// The event is one of an exception, and its thread stands still.
    unsafe fn stopped(&mut self, event: &DEBUG_EVENT) -> NTSTATUS {
        let what = event.u.Exception.ExceptionRecord;
        let (process, thread) = (event.dwProcessId, event.dwThreadId);
        let Some((handle, _)) = self.processes.get(&process).copied() else {
            return DBG_EXCEPTION_NOT_HANDLED;
        };
        if what.ExceptionCode == EXCEPTION_SINGLE_STEP {
            return match self.stepped(process, thread) {
                true => DBG_CONTINUE,
                false => DBG_EXCEPTION_NOT_HANDLED,
            };
        }
        if what.ExceptionCode != EXCEPTION_BREAKPOINT {
            return DBG_EXCEPTION_NOT_HANDLED;
        }
        let at = what.ExceptionAddress as usize;
        let Some((_, first, way)) = self.ways.iter().copied().find(|(way, ..)| *way == at) else {
            // The one with which a debugger begins.
            return DBG_CONTINUE;
        };
        let of = self.threads[&thread].0;
        let mut registers = Registers(CONTEXT {
            ContextFlags: CONTEXT_FULL_AMD64,
            ..Default::default()
        });
        GetThreadContext(of, &mut registers.0).unwrap();
        registers.0.Rip = at as u64;
        let is_of_it = |other: &u32| {
            self.threads
                .get(other)
                .is_some_and(|(_, of)| *of == process)
        };
        if self.steps.keys().any(is_of_it) {
            // Another one was here at the same moment and does its step while this one stands still. Then it comes again.
            SetThreadContext(of, &registers.0).unwrap();
            return DBG_CONTINUE;
        }
        self.notes(process, handle, way, &registers.0);
        // Nobody else gets past while it does not stop here.
        self.others(process, thread, |of| SuspendThread(of));
        puts(handle, at, first);
        registers.0.EFlags |= 0x100;
        SetThreadContext(of, &registers.0).unwrap();
        self.steps.insert(thread, at);
        DBG_CONTINUE
    }

    /// All threads of the process but that one.
    fn others(&self, process: u32, but: u32, does: impl Fn(HANDLE) -> u32) {
        for (thread, (handle, of)) in &self.threads {
            if *of == process && *thread != but {
                // One that is about to end cannot be held, and does nothing any more.
                does(*handle);
            }
        }
    }

    fn notes(&mut self, process: u32, handle: HANDLE, way: Way, with: &CONTEXT) {
        if way != Way::Raw {
            self.heard.asked.push(Asked::Hook {
                process,
                kind: with.Rcx as i32,
                thread: if way == Way::Hook {
                    with.R9 as u32
                } else {
                    u32::MAX
                },
            });
            return;
        }
        for n in 0..with.Rdx as u32 as usize {
            let mut one = [0; size_of::<RAWINPUTDEVICE>()];
            assert!(reads(handle, with.Rcx as usize + n * one.len(), &mut one));
            let short = |at: usize| u16::from_le_bytes([one[at], one[at + 1]]);
            self.heard.asked.push(Asked::Raw {
                process,
                device: (short(0), short(2)),
                flags: u32::from(short(4)) | u32::from(short(6)) << 16,
            });
        }
    }
}

fn reads(of: HANDLE, at: usize, to: &mut [u8]) -> bool {
    // SAFETY: the place is of the length said; the address is only one in the other process.
    unsafe { ReadProcessMemory(of, at as _, to.as_mut_ptr().cast(), to.len(), None) }.is_ok()
}

fn puts(to: HANDLE, at: usize, byte: u8) -> bool {
    // SAFETY: as above. All of its threads stand still, or it is the byte that was there.
    unsafe {
        let done = WriteProcessMemory(to, at as _, (&raw const byte).cast(), 1, None).is_ok();
        let _ = FlushInstructionCache(to, Some(at as _), 1);
        done
    }
}

/// Does both once its input is at its end, until it is ended.
pub fn spies() {
    unsafe extern "system" fn passes(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: what came is given on.
        unsafe { CallNextHookEx(None, code, w, l) }
    }
    std::io::stdin().read_line(&mut String::new()).unwrap();
    // SAFETY: all outlive the calls, and the function lives as long as this program.
    unsafe {
        let own = GetModuleHandleW(None).unwrap();
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        );
        let device = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 6,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: window.unwrap(),
        };
        RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32).unwrap();
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(passes), Some(own.into()), 0).unwrap();
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

use std::sync::Mutex;
use std::time::{Duration, Instant};

const COOLDOWN: Duration = Duration::from_secs(15);
static LAST_RUN: Mutex<Option<Instant>> = Mutex::new(None);

#[derive(serde::Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report {
    trimmed: usize,
    available_gain: u64,
}

#[tauri::command]
pub(super) async fn clean_memory(window: tauri::WebviewWindow) -> Result<Report, &'static str> {
    if !matches!(window.label(), "main" | "mini") || !window.is_visible().unwrap_or(false) {
        return Err("unavailable");
    }
    {
        let mut last = LAST_RUN.lock().map_err(|_| "failed")?;
        if last.is_some_and(|t| t.elapsed() < COOLDOWN) {
            return Err("cooldown");
        }
        *last = Some(Instant::now());
    }
    #[cfg(windows)]
    return tauri::async_runtime::spawn_blocking(win::clean)
        .await
        .map_err(|_| "failed")?;
    #[cfg(not(windows))]
    Err("unavailable")
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        collections::HashMap,
        mem::size_of,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        thread::sleep,
    };
    use windows_sys::Win32::{
        Foundation::{FILETIME, HANDLE, HWND, LPARAM},
        System::{
            ProcessStatus::K32EmptyWorkingSet,
            SystemInformation::{GetWindowsDirectoryW, GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::{
                GetProcessIoCounters, GetProcessTimes, IsProcessCritical, OpenProcess,
                QueryFullProcessImageNameW, IO_COUNTERS, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SET_QUOTA,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        },
    };

    // Only apps with visible top-level windows on this desktop qualify.
    // One restored window vetoes the whole process, including multi-window apps.
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        if IsWindowVisible(hwnd) != 0 {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let windows = &mut *(data as *mut HashMap<u32, bool>);
            *windows.entry(pid).or_insert(true) &= IsIconic(hwnd) != 0;
        }
        1
    }

    fn minimized() -> Result<HashMap<u32, bool>, &'static str> {
        let mut windows = HashMap::new();
        // EnumWindows runs visit synchronously while this map is live.
        if unsafe { EnumWindows(Some(visit), &mut windows as *mut _ as LPARAM) } == 0 {
            return Err("failed");
        }
        windows.retain(|&pid, all_min| *all_min && pid > 4 && pid != std::process::id());
        Ok(windows)
    }

    fn foreground() -> u32 {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        }
        pid
    }

    fn available() -> Result<u64, &'static str> {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
            return Err("failed");
        }
        Ok(status.ullAvailPhys)
    }

    fn open(pid: u32, system: &str) -> Option<OwnedHandle> {
        // Keep the original handle throughout both samples to prevent PID reuse.
        unsafe {
            let raw = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                0,
                pid,
            );
            if raw.is_null() {
                return None;
            }
            let handle = OwnedHandle::from_raw_handle(raw);
            let mut critical = 0;
            let mut path = [0u16; 1024];
            let mut len = path.len() as u32;
            if IsProcessCritical(raw, &mut critical) == 0
                || critical != 0
                || QueryFullProcessImageNameW(raw, 0, path.as_mut_ptr(), &mut len) == 0
                || String::from_utf16_lossy(&path[..len as usize])
                    .to_lowercase()
                    .starts_with(system)
            {
                return None;
            }
            Some(handle)
        }
    }

    #[derive(Clone, Copy)]
    struct Activity {
        cpu: u64,
        io: u64,
    }
    impl Activity {
        fn idle_since(self, old: Self) -> bool {
            // At most 16 ms of CPU time and 64 KiB of I/O over the observation.
            self.cpu.abs_diff(old.cpu) <= 160_000 && self.io.abs_diff(old.io) <= 65_536
        }
    }

    fn activity(handle: HANDLE) -> Option<Activity> {
        let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        let mut io = IO_COUNTERS::default();
        let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
        unsafe {
            if GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user) == 0
                || GetProcessIoCounters(handle, &mut io) == 0
            {
                return None;
            }
        }
        Some(Activity {
            cpu: ticks(kernel) + ticks(user),
            io: io.ReadTransferCount + io.WriteTransferCount,
        })
    }

    pub(super) fn clean() -> Result<Report, &'static str> {
        clean_matching(|_| true)
    }

    fn clean_matching(include: impl Fn(u32) -> bool) -> Result<Report, &'static str> {
        let mut dir = [0u16; 512];
        let len = unsafe { GetWindowsDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
        if len == 0 || len >= dir.len() {
            return Err("failed");
        }
        let system = String::from_utf16_lossy(&dir[..len]).to_lowercase() + "\\";
        let active = foreground();
        let candidates: Vec<_> = minimized()?
            .into_keys()
            .filter(|&pid| pid != active && include(pid))
            .filter_map(|pid| {
                let handle = open(pid, &system)?;
                let sample = activity(handle.as_raw_handle())?;
                Some((pid, handle, sample))
            })
            .collect();
        if candidates.is_empty() {
            return Ok(Report {
                trimmed: 0,
                available_gain: 0,
            });
        }
        sleep(Duration::from_millis(800));
        let still_minimized = minimized()?;
        let before = available()?;
        let mut attempted = 0;
        let mut trimmed = 0;
        for (pid, handle, sample) in candidates {
            let raw = handle.as_raw_handle();
            if !still_minimized.contains_key(&pid)
                || !activity(raw).is_some_and(|a| a.idle_since(sample))
                || foreground() == pid
            {
                continue;
            }
            attempted += 1;
            if unsafe { K32EmptyWorkingSet(raw) } != 0 {
                trimmed += 1;
            }
        }
        if attempted > 0 && trimmed == 0 {
            return Err("failed");
        }
        if trimmed == 0 {
            return Ok(Report {
                trimmed,
                available_gain: 0,
            });
        }
        sleep(Duration::from_millis(400));
        Ok(Report {
            trimmed,
            available_gain: available()?.saturating_sub(before),
        })
    }

    // Only touch the test child. Run explicitly on an interactive Windows desktop.
    #[test]
    #[ignore = "requires Python with tkinter and psutil on Windows"]
    fn trim_minimized_fixture() {
        use std::io::{BufRead, BufReader, Write};
        use std::process::{Command, Stdio};
        let mut child = Command::new("python")
            .args([
                "-u",
                "-c",
                r#"
import tkinter as tk, psutil, time
root = tk.Tk()
root.title("yo-monitor test")
root.geometry("160x60")
root.update()
print("ready")
input()
import ctypes
u = ctypes.windll.user32
u.ShowWindow(u.GetAncestor(root.winfo_id(),2),6)
root.update()
time.sleep(.3)
data = bytearray(b'x') * (96 << 20)
proc = psutil.Process()
print(proc.memory_info().rss)
input()
print(proc.memory_info().rss)
assert data[0] == data[-1] == 120
root.destroy()
"#,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let pid = child.id();
        assert_eq!(lines.next().unwrap().unwrap(), "ready");
        assert!(!minimized().unwrap().contains_key(&pid));
        writeln!(input).unwrap();
        let before: u64 = lines.next().unwrap().unwrap().parse().unwrap();
        assert!(
            minimized().unwrap().contains_key(&pid),
            "fixture did not minimize"
        );
        assert_ne!(foreground(), pid);
        let report = clean_matching(|p| p == pid).unwrap();
        writeln!(input).unwrap();
        let after: u64 = lines.next().unwrap().unwrap().parse().unwrap();
        assert!(child.wait().unwrap().success());
        println!("Working set {before} -> {after}, {report:?}");
        assert_eq!(report.trimmed, 1);
        assert!(after < before);
    }

    #[test]
    fn skips_busy_apps() {
        let old = Activity { cpu: 10, io: 3 };
        assert!(old.idle_since(old));
        assert!(!Activity { cpu: 320000, ..old }.idle_since(old));
        assert!(!Activity { io: 100000, ..old }.idle_since(old));
    }
}

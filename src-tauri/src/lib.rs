mod collector;
mod cleanup;
mod perf;
mod sensors;
#[cfg(windows)]
mod startup;
mod tray;

use perf::PerfCounters;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use sysinfo::{
    CpuRefreshKind, MemoryRefreshKind, Networks, Pid, ProcessRefreshKind, RefreshKind, System,
};
use tauri::{AppHandle, Manager, PhysicalPosition, State};

/// 共享的采集状态。sysinfo / PDH 的 CPU、网络、磁盘 IO 都是
/// “两次采样之间的增量”，所以实例必须常驻复用，不能每次新建。
pub struct MonitorState {
    inner: OnceLock<MonitorInner>,
}

struct MonitorInner {
    collector: std::sync::Arc<Mutex<collector::Collector>>,
    system: Mutex<System>,
    networks: Mutex<Networks>,
    temperatures: std::sync::Arc<Mutex<sensors::Readings>>,
    /// Windows PDH 计数器 + ETW 单进程网络（非 Windows 为空实现）
    perf: Mutex<PerfCounters>,
    last_tick: Mutex<Instant>,
}

impl MonitorState {
    fn new() -> Self {
        Self {
            inner: OnceLock::new(),
        }
    }

    /// 首次调用命令时才真正初始化 sysinfo（此时窗口已创建，
    /// 且 async 命令运行在线程池而非主线程，不会与窗口的 COM 模式冲突）。
    ///
    /// 注意：不要命名为 `inner()`，会与 `tauri::State::inner()` 冲突，
    /// 命令参数上的 `state.inner()` 实际返回的是 `&MonitorState` 而不是 `&MonitorInner`。
    fn core(&self, english: bool) -> &MonitorInner {
        self.inner.get_or_init(|| MonitorInner::new(english))
    }
}

impl MonitorInner {
    fn new(english: bool) -> Self {
        let system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything())
                .with_processes(ProcessRefreshKind::everything()),
        );
        Self {
            system: Mutex::new(system),
            networks: Mutex::new(Networks::new_with_refreshed_list()),
            temperatures: sensors::start(),
            collector: collector::Collector::start(english),
            perf: Mutex::new(PerfCounters::new()),
            last_tick: Mutex::new(Instant::now()),
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProcessInfo {
    pid: u32,
    name: String,
    memory_bytes: u64,
    /// 已按逻辑核心数归一化到 0~100，与任务管理器口径一致
    cpu_percent: f32,
    /// 自上次刷新以来的磁盘读写字节（近似进程 IO 活跃度）
    disk_read_bytes: u64,
    disk_write_bytes: u64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct NetProcessInfo {
    pid: u32,
    name: String,
    memory_bytes: u64,
    cpu_percent: f32,
    down_bps: f64,
    up_bps: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stats {
    /// CPU 总占用（Windows 取 PDH % Processor Utility，任务管理器口径）
    cpu_percent: f32,
    top_cpu_processes: Vec<ProcessInfo>,
    ram_percent: f32,
    ram_used_bytes: u64,
    ram_total_bytes: u64,
    /// 按内存占用排序的前 N 个进程
    top_processes: Vec<ProcessInfo>,
    /// 磁盘活动时间百分比（任务管理器口径，不是容量占用）
    disk_percent: f32,
    disk_read_bps: f64,
    disk_write_bps: f64,
    /// 磁盘 IO 活跃的进程
    top_disk_processes: Vec<ProcessInfo>,
    net_down_bps: f64,
    net_up_bps: f64,
    /// 高网络占用进程（ETW 统计；无管理员权限时为空且 net_process_available=false）
    top_net_processes: Vec<NetProcessInfo>,
    net_process_available: bool,
    collector_error: Option<&'static str>,
    driver_status: Option<String>,
    temperatures: sensors::Readings,
    uptime_secs: u64,
}

#[tauri::command]
async fn get_stats(
    window: tauri::WebviewWindow,
    english: bool,
    state: State<'_, MonitorState>,
) -> Result<Option<Stats>, String> {
    // Hidden WebViews can run timers before the first visibilitychange.
    if !window.is_visible().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let inner = state.core(english);
    // 本次采样间隔（秒），用于把增量字节换算成速率
    let elapsed = {
        let mut last = inner.last_tick.lock().unwrap();
        let e = last.elapsed().as_secs_f64().max(0.001);
        *last = Instant::now();
        e
    };

    let (sys_cpu_percent, ram_used, ram_total, processes, io_read, io_write) = {
        let mut sys = inner.system.lock().unwrap();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        // 显式指定刷新项，确保进程 CPU 每次都更新（只调 refresh_processes 时
        // 进程 CPU 可能停留在初始值 0）
        sys.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage(),
        );
        // sysinfo 的进程 CPU 是“单核口径”，可超过 100；除以逻辑核心数
        // 归一化到 0~100，与任务管理器一致
        let logical_cores = sys.cpus().len().max(1) as f32;

        let mut procs: Vec<ProcessInfo> = Vec::with_capacity(sys.processes().len());
        let (mut read_sum, mut write_sum) = (0u64, 0u64);
        for (pid, p) in sys.processes() {
            let io = p.disk_usage();
            read_sum += io.read_bytes;
            write_sum += io.written_bytes;
            procs.push(ProcessInfo {
                pid: pid.as_u32(),
                name: p.name().to_string_lossy().into_owned(),
                memory_bytes: p.memory(),
                cpu_percent: p.cpu_usage() / logical_cores,
                disk_read_bytes: io.read_bytes,
                disk_write_bytes: io.written_bytes,
            });
        }
        (
            sys.global_cpu_usage(),
            sys.used_memory(),
            sys.total_memory(),
            procs,
            read_sum,
            write_sum,
        )
    };

    let by_pid: HashMap<u32, (String, u64, f32)> = processes
        .iter()
        .map(|p| (p.pid, (p.name.clone(), p.memory_bytes, p.cpu_percent)))
        .collect();

    let mut top_processes = processes.clone();
    top_processes.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
    top_processes.truncate(8);

    let mut top_cpu_processes = processes.clone();
    top_cpu_processes.sort_by(|a, b| {
        b.cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    top_cpu_processes.truncate(8);

    let mut top_disk_processes = processes;
    top_disk_processes.sort_by(|a, b| {
        (b.disk_read_bytes + b.disk_write_bytes).cmp(&(a.disk_read_bytes + a.disk_write_bytes))
    });
    top_disk_processes.truncate(8);

    // PDH：CPU 总占用 / 磁盘活动时间 / 磁盘读写速率；ETW：单进程网络
    let (perf_sample, mut net_by_pid, mut net_process_available) = {
        let mut perf = inner.perf.lock().unwrap();
        let sample = perf.sample();
        let net = perf.drain_net(elapsed);
        (sample, net, perf.etw_available)
    };

    let mut temperatures = inner.temperatures.lock().unwrap().clone();
    let (collector_error, driver_status) = {
        let c = inner.collector.lock().unwrap();
        c.apply(
            &mut temperatures,
            &mut net_by_pid,
            &mut net_process_available,
        );
        (c.error, c.driver_status())
    };
    let mut top_net_processes: Vec<NetProcessInfo> = net_by_pid
        .into_iter()
        .filter(|(_, down, up)| *down > 0.0 || *up > 0.0)
        .map(|(pid, down_bps, up_bps)| {
            let proc = by_pid.get(&pid);
            NetProcessInfo {
                pid,
                name: proc
                    .map(|p| p.0.clone())
                    .unwrap_or_else(|| format!("PID {pid}")),
                memory_bytes: proc.map(|p| p.1).unwrap_or(0),
                cpu_percent: proc.map(|p| p.2).unwrap_or(0.0),
                down_bps,
                up_bps,
            }
        })
        .collect();
    top_net_processes.sort_by(|a, b| {
        (b.down_bps + b.up_bps)
            .partial_cmp(&(a.down_bps + a.up_bps))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    top_net_processes.truncate(8);

    let (net_down, net_up) = {
        let mut networks = inner.networks.lock().unwrap();
        networks.refresh(true);
        let mut down = 0u64;
        let mut up = 0u64;
        for (_, data) in networks.iter() {
            down += data.received();
            up += data.transmitted();
        }
        (down as f64 / elapsed, up as f64 / elapsed)
    };

    let (cpu_percent, disk_percent, disk_read_bps, disk_write_bps) = match perf_sample {
        Some(s) => (
            s.cpu_percent as f32,
            s.disk_active_percent as f32,
            s.disk_read_bps,
            s.disk_write_bps,
        ),
        // 非 Windows / PDH 不可用时的兜底：CPU 用 sysinfo，
        // 磁盘活动率用进程 IO 速率粗估（100 MB/s 视为满格）
        None => {
            let read_bps = io_read as f64 / elapsed;
            let write_bps = io_write as f64 / elapsed;
            let active = ((read_bps + write_bps) / (100.0 * 1024.0 * 1024.0) * 100.0)
                .clamp(0.0, 100.0) as f32;
            (sys_cpu_percent, active, read_bps, write_bps)
        }
    };

    Ok(Some(Stats {
        cpu_percent,
        top_cpu_processes,
        ram_percent: if ram_total == 0 {
            0.0
        } else {
            ram_used as f32 / ram_total as f32 * 100.0
        },
        ram_used_bytes: ram_used,
        ram_total_bytes: ram_total,
        top_processes,
        disk_percent,
        disk_read_bps,
        disk_write_bps,
        top_disk_processes,
        net_down_bps: net_down,
        net_up_bps: net_up,
        top_net_processes,
        net_process_available,
        collector_error,
        driver_status,
        temperatures,
        uptime_secs: System::uptime(),
    }))
}

/// 结束指定进程。前端会先弹确认框，这里只负责执行。
#[tauri::command]
async fn kill_process(pid: u32, state: State<'_, MonitorState>) -> Result<bool, String> {
    let sys = state.core(false).system.lock().unwrap();
    match sys.process(Pid::from_u32(pid)) {
        Some(process) => Ok(process.kill()),
        None => Err(format!("进程 {pid} 不存在或已退出")),
    }
}

#[derive(Default)]
struct Pin(std::sync::atomic::AtomicBool);

fn pinned(app: &AppHandle) -> bool {
    app.state::<Pin>()
        .0
        .load(std::sync::atomic::Ordering::Relaxed)
}

#[tauri::command]
fn set_pinned(app: AppHandle, enabled: bool) -> tauri::Result<()> {
    if let Some(bar) = app.get_webview_window("mini") {
        if enabled {
            bar.set_always_on_bottom(false)?;
        }
        bar.set_always_on_top(enabled)?;
        if !enabled {
            bar.set_always_on_bottom(true)?;
        }
    }
    if let Some(main) = app.get_webview_window("main") {
        main.set_always_on_top(enabled)?;
    }
    app.state::<Pin>()
        .0
        .store(enabled, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

fn bar_size(scale: f64) -> tauri::PhysicalSize<u32> {
    tauri::LogicalSize::new(352., 44.).to_physical(scale)
}

#[tauri::command]
fn fit_mini(window: tauri::WebviewWindow) -> tauri::Result<()> {
    if window.label() != "mini" || !window.is_visible()? {
        return Ok(());
    }
    if let Some(screen) = window.current_monitor()? {
        let desired = bar_size(screen.scale_factor());
        if window.outer_size()? != desired {
            window.set_size(desired)?;
            let area = screen.work_area();
            let pos = window.outer_position()?;
            let x = pos.x.clamp(
                area.position.x,
                area.position.x + area.size.width.saturating_sub(desired.width) as i32,
            );
            let y = pos.y.clamp(
                area.position.y,
                area.position.y + area.size.height.saturating_sub(desired.height) as i32,
            );
            if (x, y) != (pos.x, pos.y) {
                window.set_position(PhysicalPosition::new(x, y))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod bar_tests {
    use super::*;
    #[test]
    fn bar_matches_config_across_dpi_settings() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let windows = config["app"]["windows"].as_array().unwrap();
        let main = windows.iter().find(|w| w["label"] == "main").unwrap();
        let mini = windows.iter().find(|w| w["label"] == "mini").unwrap();
        assert_eq!(main["width"], 400);
        assert_eq!(mini["width"], 352);
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let size = bar_size(scale);
            assert_eq!(
                size.width,
                (mini["width"].as_f64().unwrap() * scale).round() as u32
            );
            assert_eq!(
                size.height,
                (mini["height"].as_f64().unwrap() * scale).round() as u32
            );
        }
    }
}

#[tauri::command]
fn set_mini(app: AppHandle, mini: bool) -> Result<(), String> {
    let main = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不存在".to_string())?;
    let mini_win = app
        .get_webview_window("mini")
        .ok_or_else(|| "悬浮条窗口不存在".to_string())?;

    let (source, target) = if mini {
        (main, mini_win)
    } else {
        (mini_win, main)
    };
    let anchor = if source.is_visible().unwrap_or(false) {
        &source
    } else {
        &target
    };
    target.unminimize().map_err(|e| e.to_string())?;
    if let (Ok(pos), Ok(Some(screen))) = (anchor.outer_position(), anchor.current_monitor()) {
        let area = screen.work_area();
        let (size, ratio) = if mini {
            let size = bar_size(screen.scale_factor());
            target.set_size(size).map_err(|e| e.to_string())?;
            (size, 1.)
        } else {
            (
                target.outer_size().map_err(|e| e.to_string())?,
                screen.scale_factor() / target.scale_factor().map_err(|e| e.to_string())?,
            )
        };
        let clamp = |v: i32, origin: i32, space: u32, len: u32| {
            v.clamp(
                origin,
                origin + space.saturating_sub((len as f64 * ratio).round() as u32) as i32,
            )
        };
        target
            .set_position(PhysicalPosition::new(
                clamp(pos.x, area.position.x, area.size.width, size.width),
                clamp(pos.y, area.position.y, area.size.height, size.height),
            ))
            .map_err(|e| e.to_string())?;
    } else {
        target.center().map_err(|e| e.to_string())?;
    }
    target.show().map_err(|e| e.to_string())?;
    if !mini {
        let _ = target.set_focus();
    }
    source.hide().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    if mini && !pinned(&app) {
        // Showing a WebView can activate it despite alwaysOnBottom.
        // Restore desktop level after both visibility changes have been dispatched.
        app.run_on_main_thread(move || {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            };
            if let Ok(hwnd) = target.hwnd() {
                // SAFETY: the owning WebviewWindow is held on its UI thread.
                unsafe {
                    SetWindowPos(
                        hwnd.0,
                        HWND_BOTTOM,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
            }
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 真正退出应用。双窗口形态下只关主窗口不够：隐藏的悬浮条窗口还在，
/// Tauri 会认为应用仍有窗口，进程不会退出，表现为“关了却还在后台跑、
/// 且无处找回”（skipTaskbar）。确认关闭后必须走这里整体退出。
#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut context = tauri::generate_context!();
    if std::env::args_os().skip(1).any(|s| s == "--silent") {
        for w in &mut context.config_mut().app.windows {
            w.visible = false;
            w.focus = false;
        }
    }
    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
        if !args.iter().skip(1).any(|s| s == "--silent") {
            let _ = set_mini(app.clone(), false);
        }
    }));
    builder
        .manage(Pin::default())
        .manage(MonitorState::new())
        .setup(|app| {
            #[cfg(windows)]
            if !cfg!(debug_assertions) {
                let _ = startup::migrate_startup();
            }
            tray::build(app.handle())?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_stats,
            cleanup::clean_memory,
            kill_process,
            set_mini,
            quit_app,
            fit_mini,
            set_pinned,
            tray::context_menu,
            tray::tray_ready,
            tray::tray_present,
            tray::tray_action,
            tray::sync_language
        ])
        .run(context)
        .expect("error while running tauri application");
}

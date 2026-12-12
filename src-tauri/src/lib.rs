use serde::Serialize;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use sysinfo::{
    Components, CpuRefreshKind, Disks, MemoryRefreshKind, Networks, Pid, ProcessRefreshKind,
    RefreshKind, System,
};
use tauri::State;

/// 共享的采集状态。sysinfo 的 CPU / 网络 / 磁盘 IO 都是
/// “两次 refresh 之间的增量”，所以实例必须常驻复用，不能每次新建。
pub struct MonitorState {
    inner: OnceLock<MonitorInner>,
}

struct MonitorInner {
    system: Mutex<System>,
    networks: Mutex<Networks>,
    disks: Mutex<Disks>,
    components: Mutex<Components>,
    last_tick: Mutex<Instant>,
}

impl MonitorState {
    fn new() -> Self {
        Self { inner: OnceLock::new() }
    }

    /// 首次调用命令时才真正初始化 sysinfo（此时窗口已创建，
    /// 且 async 命令运行在线程池而非主线程，不会与窗口的 COM 模式冲突）。
    ///
    /// 注意：不要命名为 `inner()`，会与 `tauri::State::inner()` 冲突，
    /// 命令参数上的 `state.inner()` 实际返回的是 `&MonitorState` 而不是 `&MonitorInner`。
    fn core(&self) -> &MonitorInner {
        self.inner.get_or_init(MonitorInner::new)
    }
}

impl MonitorInner {
    fn new() -> Self {
        let system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything())
                .with_processes(ProcessRefreshKind::everything()),
        );
        Self {
            system: Mutex::new(system),
            networks: Mutex::new(Networks::new_with_refreshed_list()),
            disks: Mutex::new(Disks::new_with_refreshed_list()),
            components: Mutex::new(Components::new_with_refreshed_list()),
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
    cpu_percent: f32,
    /// 自上次刷新以来的磁盘读写字节（近似进程 IO 活跃度）
    disk_read_bytes: u64,
    disk_write_bytes: u64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct TempInfo {
    label: String,
    celsius: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stats {
    cpu_percent: f32,
    ram_percent: f32,
    ram_used_bytes: u64,
    ram_total_bytes: u64,
    /// 磁盘容量占用率（所有挂载点合计）
    disk_percent: f32,
    disk_used_bytes: u64,
    disk_total_bytes: u64,
    disk_read_bps: f64,
    disk_write_bps: f64,
    net_down_bps: f64,
    net_up_bps: f64,
    temperatures: Vec<TempInfo>,
    /// 按内存占用排序的前 N 个进程
    top_processes: Vec<ProcessInfo>,
    uptime_secs: u64,
}

#[tauri::command]
async fn get_stats(state: State<'_, MonitorState>) -> Result<Stats, String> {
    let inner = state.core();
    // 本次采样间隔（秒），用于把增量字节换算成速率
    let elapsed = {
        let mut last = inner.last_tick.lock().unwrap();
        let e = last.elapsed().as_secs_f64().max(0.001);
        *last = Instant::now();
        e
    };

    let (cpu_percent, ram_used, ram_total, mut processes, disk_read, disk_write) = {
        let mut sys = inner.system.lock().unwrap();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);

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
                cpu_percent: p.cpu_usage(),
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

    processes.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
    processes.truncate(8);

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

    let (disk_used, disk_total) = {
        let mut disks = inner.disks.lock().unwrap();
        disks.refresh(true);
        let mut total = 0u64;
        let mut available = 0u64;
        for disk in disks.iter() {
            total += disk.total_space();
            available += disk.available_space();
        }
        (total.saturating_sub(available), total)
    };

    let temperatures = {
        let mut components = inner.components.lock().unwrap();
        components.refresh(true);
        components
            .iter()
            .filter_map(|c| {
                c.temperature().map(|t| TempInfo {
                    label: c.label().to_string(),
                    celsius: t,
                })
            })
            .collect()
    };

    let pct = |used: u64, total: u64| {
        if total == 0 {
            0.0
        } else {
            used as f32 / total as f32 * 100.0
        }
    };

    Ok(Stats {
        cpu_percent,
        ram_percent: pct(ram_used, ram_total),
        ram_used_bytes: ram_used,
        ram_total_bytes: ram_total,
        disk_percent: pct(disk_used, disk_total),
        disk_used_bytes: disk_used,
        disk_total_bytes: disk_total,
        disk_read_bps: disk_read as f64 / elapsed,
        disk_write_bps: disk_write as f64 / elapsed,
        net_down_bps: net_down,
        net_up_bps: net_up,
        temperatures,
        top_processes: processes,
        uptime_secs: System::uptime(),
    })
}

/// 结束指定进程。前端会先弹确认框，这里只负责执行。
#[tauri::command]
async fn kill_process(pid: u32, state: State<'_, MonitorState>) -> Result<bool, String> {
    let sys = state.core().system.lock().unwrap();
    match sys.process(Pid::from_u32(pid)) {
        Some(process) => Ok(process.kill()),
        None => Err(format!("进程 {pid} 不存在或已退出")),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(MonitorState::new())
        .invoke_handler(tauri::generate_handler![get_stats, kill_process])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

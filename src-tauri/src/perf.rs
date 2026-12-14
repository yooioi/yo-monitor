//! Windows 性能计数器（PDH）+ ETW 单进程网络流量。
//!
//! - CPU 总占用：`\Processor Information(_Total)\% Processor Utility`
//!   这是任务管理器用的口径（含睿频），sysinfo 的 global_cpu_usage 与之偏差较大。
//! - 磁盘占用：`100 - \PhysicalDisk(_Total)\% Idle Time`，即任务管理器的“活动时间”百分比，
//!   不是容量占用率。磁盘读写速率也取 PDH 的 Disk Read/Write Bytes/sec。
//! - 单进程网络：ETW `Microsoft-Windows-Kernel-Network` 的收发事件（按 PID 累计 size）。
//!   该 provider 通常需要管理员权限，启动失败时 `etw_available=false`，前端会提示。
//!
//! 非 Windows 平台全部返回 None / 空，前端与上层走 sysinfo 兜底。


#[derive(Clone, Copy, Debug)]
pub struct PerfSample {
    pub cpu_percent: f64,
    pub disk_active_percent: f64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
}

#[cfg(windows)]
mod imp {
    use super::PerfSample;
    use ferrisetw::parser::Parser;
    use ferrisetw::provider::Provider;
    use ferrisetw::schema_locator::SchemaLocator;
    use ferrisetw::trace::UserTrace;
    use ferrisetw::EventRecord;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use windows::core::PCWSTR;
    use windows::Win32::System::Performance::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Pdh {
        query: isize,
        cpu_utility: isize,
        disk_idle: isize,
        disk_read: isize,
        disk_write: isize,
    }
    // PDH 句柄只在本结构的方法里使用，且外层有 Mutex 保护
    unsafe impl Send for Pdh {}

    impl Pdh {
        fn new() -> Option<Self> {
            unsafe {
                let mut query: isize = 0;
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                    return None;
                }
                let add = |path: &str| -> Option<isize> {
                    let p = wide(path);
                    let mut counter: isize = 0;
                    if PdhAddEnglishCounterW(query, PCWSTR(p.as_ptr()), 0, &mut counter) != 0 {
                        None
                    } else {
                        Some(counter)
                    }
                };
                let pdh = Self {
                    query,
                    cpu_utility: add(r"\Processor Information(_Total)\% Processor Utility")?,
                    disk_idle: add(r"\PhysicalDisk(_Total)\% Idle Time")?,
                    disk_read: add(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec")?,
                    disk_write: add(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec")?,
                };
                // 速率类计数器需要两次采样，第一次先 collect 打底
                PdhCollectQueryData(pdh.query);
                Some(pdh)
            }
        }

        fn value(&self, counter: isize) -> Option<f64> {
            unsafe {
                let mut v = PDH_FMT_COUNTERVALUE::default();
                if PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut v) != 0 {
                    return None;
                }
                Some(v.Anonymous.doubleValue)
            }
        }

        fn sample(&mut self) -> Option<PerfSample> {
            unsafe {
                PdhCollectQueryData(self.query);
            }
            Some(PerfSample {
                cpu_percent: self.value(self.cpu_utility)?.clamp(0.0, 100.0),
                disk_active_percent: (100.0 - self.value(self.disk_idle)?).clamp(0.0, 100.0),
                disk_read_bps: self.value(self.disk_read)?.max(0.0),
                disk_write_bps: self.value(self.disk_write)?.max(0.0),
            })
        }
    }

    impl Drop for Pdh {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }

    type NetAccum = Arc<Mutex<HashMap<u32, (u64, u64)>>>; // pid -> (down, up) 字节

    fn start_etw_once(accum: NetAccum) -> Result<UserTrace, String> {
        // Kernel-Network 事件：10/26/42/58 = 发送，11/27/43/59 = 接收
        // （TCP/UDP × IPv4/IPv6）。PID 在事件 payload 里，不用 header 的 process_id。
        let callback = move |record: &EventRecord, schema_locator: &SchemaLocator| {
            let sent = match record.event_id() {
                10 | 26 | 42 | 58 => true,
                11 | 27 | 43 | 59 => false,
                _ => return,
            };
            if let Ok(schema) = schema_locator.event_schema(record) {
                let parser = Parser::create(record, &schema);
                let pid: u32 = parser.try_parse("PID").unwrap_or(0);
                let size: u32 = parser.try_parse("size").unwrap_or(0);
                if pid != 0 && size > 0 {
                    if let Ok(mut map) = accum.lock() {
                        let entry = map.entry(pid).or_insert((0, 0));
                        if sent {
                            entry.1 += size as u64;
                        } else {
                            entry.0 += size as u64;
                        }
                    }
                }
            }
        };
        let provider = Provider::by_guid(0x7dd42a49_5329_4832_8dfd_43d979153a88)
            .add_callback(callback)
            .build();
        UserTrace::new()
            .named("yo-monitor-net".to_string())
            .enable(provider)
            .start_and_process()
            .map_err(|e| format!("{e:?}"))
    }

    fn start_etw(accum: NetAccum) -> Result<UserTrace, String> {
        match start_etw_once(accum.clone()) {
            Ok(trace) => Ok(trace),
            Err(first_err) => {
                // 上次进程异常退出（崩溃/被强杀）时，同名 ETW 会话可能还留着，
                // 新会话会因重名启动失败——表现为明明是管理员、网络页却提示
                // 无权限。先停掉同名残留会话再重试一次；若失败原因是非管理员，
                // 停会话和重试都会同样失败，结果不变。
                let _ = ferrisetw::trace::stop_trace_by_name("yo-monitor-net");
                start_etw_once(accum).map_err(|_| first_err)
            }
        }
    }

    pub struct PerfCounters {
        pdh: Option<Pdh>,
        // 持有 trace 句柄，drop 即停止 ETW 会话
        _etw_trace: Option<UserTrace>,
        net_accum: NetAccum,
        pub etw_available: bool,
        etw_tried: bool,
    }

    impl PerfCounters {
        pub fn new() -> Self {
            Self {
                pdh: Pdh::new(),
                _etw_trace: None,
                net_accum: Arc::new(Mutex::new(HashMap::new())),
                etw_available: false,
                etw_tried: false,
            }
        }

        pub fn sample(&mut self) -> Option<PerfSample> {
            if !self.etw_tried {
                self.etw_tried = true;
                match start_etw(self.net_accum.clone()) {
                    Ok(trace) => {
                        self._etw_trace = Some(trace);
                        self.etw_available = true;
                    }
                    Err(_) => self.etw_available = false,
                }
            }
            self.pdh.as_mut().and_then(|pdh| pdh.sample())
        }

        /// 取走自上次调用以来各进程的网络字节，换算成 B/s：(pid, down_bps, up_bps)
        pub fn drain_net(&mut self, elapsed_secs: f64) -> Vec<(u32, f64, f64)> {
            let mut map = match self.net_accum.lock() {
                Ok(map) => map,
                Err(_) => return Vec::new(),
            };
            let drained: Vec<(u32, f64, f64)> = map
                .drain()
                .map(|(pid, (down, up))| {
                    (pid, down as f64 / elapsed_secs, up as f64 / elapsed_secs)
                })
                .collect();
            drained
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::PerfSample;
    use std::collections::HashMap;

    pub struct PerfCounters {
        pub etw_available: bool,
    }

    impl PerfCounters {
        pub fn new() -> Self {
            Self { etw_available: false }
        }
        pub fn sample(&mut self) -> Option<PerfSample> {
            None
        }
        pub fn drain_net(&mut self, _elapsed_secs: f64) -> Vec<(u32, f64, f64)> {
            let _: HashMap<u32, (u64, u64)> = HashMap::new();
            Vec::new()
        }
    }
}

pub use imp::PerfCounters;

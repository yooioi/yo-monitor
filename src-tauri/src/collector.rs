use crate::sensors::{self, Sensor};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    driver: String,
    rows: Vec<Sensor>,
    bytes: HashMap<u32, [u64; 2]>,
    seconds: f64,
    listening: bool,
}

#[derive(Default)]
pub struct Collector {
    snapshot: Option<(Instant, Snapshot)>,
    pub error: Option<&'static str>,
}

impl Collector {
    pub fn start(english: bool) -> Arc<Mutex<Self>> {
        let state = Arc::new(Mutex::new(Self::default()));
        #[cfg(windows)]
        {
            let handle = Arc::clone(&state);
            std::thread::spawn(move || {
                let err = listen(&handle, english).err().unwrap_or("采集器已断开");
                *handle.lock().unwrap() = Collector {
                    snapshot: None,
                    error: Some(err),
                };
            });
        }
        state
    }
    pub fn driver_status(&self) -> Option<String> {
        self.snapshot
            .as_ref()
            .filter(|(at, _)| at.elapsed().as_secs() < 5)
            .map(|(_, s)| s.driver.clone())
    }

    pub fn apply(
        &self,
        temps: &mut sensors::Readings,
        net: &mut Vec<(u32, f64, f64)>,
        available: &mut bool,
    ) {
        let Some((at, s)) = &self.snapshot else {
            return;
        };
        if at.elapsed().as_secs() >= 5 {
            return;
        }
        sensors::merge(temps, s.rows.clone());
        if s.listening && s.seconds > 0. {
            *available = true;
            *net = s
                .bytes
                .iter()
                .map(|(&pid, &[rx, tx])| (pid, rx as f64 / s.seconds, tx as f64 / s.seconds))
                .collect();
        }
    }
}

#[cfg(windows)]
fn listen(state: &Mutex<Collector>, english: bool) -> Result<(), &'static str> {
    use sha2::{Digest, Sha256};
    use std::{
        fs::OpenOptions,
        io::{BufRead, BufReader, Read},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
        time::Duration,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let path = std::env::current_exe()
        .map_err(|_| "无法定位应用")?
        .with_file_name("resources")
        .join("yo-monitor-collector.exe");
    // Keep the verified executable locked against replacement until launch.
    let mut exe = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .map_err(|_| "缺少采集组件，请完整解压应用")?;
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = exe.read(&mut buf).map_err(|_| "采集器读取失败")?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if hash
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        != env!("COLLECTOR_HASH")
    {
        return Err("采集器版本不匹配");
    }
    let pid = std::process::id();
    let file: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let args: Vec<_> = format!("{pid} {}", if english { "en" } else { "zh" })
        .encode_utf16()
        .chain([0])
        .collect();
    // Only the fixed collector requests elevation. It has no command input.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            windows_sys::w!("runas"),
            file.as_ptr(),
            args.as_ptr(),
            std::ptr::null(),
            0,
        )
    };
    if result as isize <= 32 {
        return Err("采集授权未完成，重启应用可重试");
    }
    drop(exe);
    let start = Instant::now();
    let pipe = loop {
        // SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS.
        if let Ok(pipe) = OpenOptions::new()
            .read(true)
            .custom_flags(0x100000)
            .open(format!(r"\\.\pipe\yo-monitor-{pid}"))
        {
            break pipe;
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err("采集器连接超时");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut reader = BufReader::new(pipe);
    loop {
        let mut line = String::new();
        let n = reader
            .by_ref()
            .take(1024 * 1024)
            .read_line(&mut line)
            .map_err(|_| "采集器读取失败")?;
        if n == 0 {
            break;
        }
        let sample = serde_json::from_str(&line).map_err(|_| "采集器数据格式错误")?;
        state.lock().unwrap().snapshot = Some((Instant::now(), sample));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_updates_hardware_and_rates_without_overwriting_gpu() {
        let sample: Snapshot=serde_json::from_str(r#"{
            "rows":[
              {"Identifier":"/intelcpu/0/temperature/22","Name":"CPU Package","SensorType":"Temperature","Value":60},
              {"Identifier":"/lpc/nct6798d/0/temperature/2","Name":"Temperature #2","SensorType":"Temperature","Value":26},
              {"Identifier":"/lpc/nct6798d/0/fan/1","Name":"Fan #2","SensorType":"Fan","Value":781},
              {"Identifier":"/lpc/nct6798d/0/fan/5","Name":"Fan #6","SensorType":"Fan","Value":2100}
            ],
            "seconds":2,"listening":true,"bytes":{"42":[1024,512]}
        }"#).unwrap();
        let mut c = Collector {
            snapshot: Some((Instant::now(), sample)),
            error: None,
        };
        let mut t = sensors::Readings::default();
        sensors::merge(&mut t,serde_json::from_str(r#"[{"Identifier":"/gpu/0","Name":"GPU Core","SensorType":"Temperature","Value":36}]"#).unwrap());
        let mut net = vec![];
        let mut ready = false;
        c.apply(&mut t, &mut net, &mut ready);
        assert!(ready);
        assert_eq!(net, vec![(42, 512., 256.)]);
        let j = serde_json::to_value(t).unwrap();
        assert_eq!(j["cpu"], 60.);
        assert_eq!(j["board"], 26.);
        assert_eq!(j["gpu"], 36.);
        assert_eq!(j["rpm"], 781.);
        c.snapshot.as_mut().unwrap().0 -= std::time::Duration::from_secs(6);
        ready = false;
        net.clear();
        c.apply(&mut sensors::Readings::default(), &mut net, &mut ready);
        assert!(!ready && net.is_empty());
    }
}

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default, Serialize, Clone)]
pub struct Readings {
    cpu: Option<f32>,
    gpu: Option<f32>,
    board: Option<f32>,
    disks: BTreeMap<u32, Option<f32>>,
    rpm: Option<f32>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Sensor {
    name: String,
    value: Option<f32>,
    identifier: String,
    sensor_type: String,
}

fn valid(t: f32) -> bool {
    t > 0. && t < 150.
}

pub(crate) fn merge(data: &mut Readings, rows: Vec<Sensor>) {
    let mut cpu = Vec::new();
    let mut gpu = Vec::new();
    let mut board = Vec::new();
    let mut fans = Vec::new();
    for row in rows {
        let Some(v) = row.value else { continue };
        let id = row.identifier.to_ascii_lowercase();
        let n = row.name.to_ascii_lowercase();
        if row.sensor_type == "Fan" {
            if (0.0..=50000.).contains(&v) && !id.contains("gpu") {
                fans.push((
                    n.contains("cpu") || (id == "/lpc/nct6798d/0/fan/1" && n == "fan #2"),
                    v,
                ));
            }
            continue;
        }
        if row.sensor_type != "Temperature" || !valid(v) {
            continue;
        }
        if id.contains("gpu") {
            gpu.push((n.contains("core"), v));
        } else if id.contains("cpu") || n.starts_with("cpu") {
            cpu.push((n.contains("package") || n.contains("tctl"), v));
        } else if id == "/lpc/nct6798d/0/temperature/2" && n == "temperature #2" {
            // LibreHardwareMonitor 0.9.6 NCT6798D source table: 0 PECI, 1 CPUTIN, 2 SYSTIN.
            board.push((true, v));
        } else if ["motherboard", "mainboard", "system", "board", "主板"]
            .iter()
            .any(|s| n.starts_with(s))
        {
            board.push((n.contains("board"), v));
        } else if id.starts_with("/hdd/") || id.starts_with("/nvme/") || id.starts_with("/ssd/") {
            if let Some(i) = id.split('/').nth(2).and_then(|i| i.parse::<u32>().ok()) {
                data.disks.entry(i).or_default().get_or_insert(v);
            }
        }
    }
    // Prefer package/core sensors and CPU fan. Break ties by highest reading.
    let best = |items: Vec<(bool, f32)>| {
        items
            .into_iter()
            .max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|p| p.1)
    };
    data.cpu = best(cpu).or(data.cpu);
    data.gpu = best(gpu).or(data.gpu);
    data.board = best(board).or(data.board);
    data.rpm = best(fans).or(data.rpm);
}

#[cfg(windows)]
fn disk_temperature(index: u32) -> Option<f32> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::System::{Ioctl::*, IO::DeviceIoControl};
    let disk = std::fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(3)
        .open(format!(r"\\.\PhysicalDrive{index}"))
        .ok()?;
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceTemperatureProperty,
        ..Default::default()
    };
    // Multiple sensors can follow the descriptor. Read only the composite sensor.
    let mut buffer = [0u32; 1024];
    let mut len = 0;
    // SAFETY: aligned descriptor buffer, live handle, synchronous call and checked length.
    let ok = unsafe {
        DeviceIoControl(
            disk.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            std::ptr::from_ref(&query).cast(),
            std::mem::size_of_val(&query) as u32,
            buffer.as_mut_ptr().cast(),
            std::mem::size_of_val(&buffer) as u32,
            &mut len,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || (len as usize) < std::mem::size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>() {
        return None;
    }
    let d = unsafe {
        &*buffer
            .as_ptr()
            .cast::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>()
    };
    let t = d.TemperatureInfo[0].Temperature as f32;
    (d.InfoCount > 0 && valid(t)).then_some(t)
}

pub fn start() -> Arc<Mutex<Readings>> {
    let cache = Arc::new(Mutex::new(Readings::default()));
    let out = Arc::clone(&cache);
    std::thread::spawn(move || {
        #[cfg(windows)]
        let com = wmi::COMLibrary::without_security().ok();
        #[cfg(windows)]
        let gpu = std::env::var_os("SystemRoot").and_then(|root| {
            let path = std::path::PathBuf::from(root).join("System32/nvml.dll");
            nvml_wrapper::Nvml::builder()
                .lib_path(path.as_os_str())
                .init()
                .ok()
        });
        #[cfg(windows)]
        let mut disks = BTreeMap::new();
        let mut tick = 0u32;
        loop {
            let mut data = Readings::default();
            #[cfg(windows)]
            {
                if tick % 5 == 0 {
                    if tick % 15 == 0 {
                        #[derive(Deserialize)]
                        struct Drive {
                            #[serde(rename = "Index")]
                            index: u32,
                        }
                        if let Some(list) = com
                            .and_then(|c| wmi::WMIConnection::new(c).ok())
                            .and_then(|db| {
                                db.raw_query::<Drive>("SELECT Index FROM Win32_DiskDrive")
                                    .ok()
                            })
                        {
                            disks = list.into_iter().map(|d| (d.index, None)).collect();
                        }
                    }
                    for (&index, reading) in &mut disks {
                        *reading = disk_temperature(index);
                    }
                }
                data.disks = disks.clone();
                if let Some(com) = com {
                    for ns in [r"ROOT\LibreHardwareMonitor", r"ROOT\OpenHardwareMonitor"] {
                        if let Ok(db) = wmi::WMIConnection::with_namespace_path(ns, com) {
                            if let Ok(rows)=db.raw_query::<Sensor>("SELECT Name, Value, Identifier, SensorType FROM Sensor WHERE SensorType = 'Temperature' OR SensorType = 'Fan'") {
                                if !rows.is_empty() { merge(&mut data,rows); break; }
                            }
                        }
                    }
                }
                if let Some(api) = &gpu {
                    use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
                    if let Some(t) = (0..api.device_count().unwrap_or(0))
                        .filter_map(|i| {
                            api.device_by_index(i)
                                .ok()?
                                .temperature(TemperatureSensor::Gpu)
                                .ok()
                        })
                        .max()
                    {
                        if valid(t as f32) {
                            data.gpu = Some(t as f32);
                        }
                    }
                }
            }
            #[cfg(not(windows))]
            merge(
                &mut data,
                sysinfo::Components::new_with_refreshed_list()
                    .iter()
                    .map(|c| Sensor {
                        name: c.label().into(),
                        identifier: c.label().into(),
                        value: c.temperature(),
                        sensor_type: "Temperature".into(),
                    })
                    .collect(),
            );
            *out.lock().unwrap() = data;
            tick = tick.wrapping_add(1);
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });
    cache
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sensor_priorities_and_units() {
        let mut d = Readings::default();
        let sensor = |id: &str, name: &str, kind: &str, value| Sensor {
            identifier: id.into(),
            name: name.into(),
            sensor_type: kind.into(),
            value: Some(value),
        };
        merge(
            &mut d,
            vec![
                sensor("/intelcpu/0", "CPU Package", "Temperature", 50.),
                sensor("/intelcpu/0", "CPU Core #1", "Temperature", 63.),
                sensor("/gpu-nvidia/0", "GPU Core", "Temperature", 39.),
                sensor("/lpc/0", "Motherboard", "Temperature", 26.),
                sensor("/lpc/0", "CPU Fan", "Fan", 828.),
                sensor("/lpc/0", "System Fan", "Fan", 960.),
                sensor("/hdd/2/temperature/0", "Temperature", "Temperature", 33.),
            ],
        );
        assert_eq!(
            (d.cpu, d.gpu, d.board, d.rpm, d.disks[&2]),
            (Some(50.), Some(39.), Some(26.), Some(828.), Some(33.))
        );
    }
}

mod provider;
use onebox::wire::{self, Message, Metric, SUBSCRIBE, Sensor, Snapshot};
use serde::Deserialize;
use std::{
    io::{self, Write},
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
struct Reading {
    sensor: Sensor,
    value: f32,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Subscription {
    minimum_interval_milliseconds: i32,
    selected_sensors: Option<Vec<Option<Sensor>>>,
    include_catalog: bool,
}

// Poll actions shared with the managed bridge. Never narrow an active
// collector. An unresolved selection expands to a full scan before publishing.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Scope {
    Full = 1,
    WithoutStorage = 3,
    Summary = 4,
}
impl Subscription {
    fn scope(&self) -> Scope {
        match &self.selected_sensors {
            Some(targets) if !self.include_catalog => {
                if targets.iter().all(Option::is_none) {
                    Scope::Summary
                } else {
                    Scope::WithoutStorage
                }
            }
            _ => Scope::Full,
        }
    }
    fn missing_target(&self, rows: &[Reading]) -> bool {
        self.selected_sensors
            .iter()
            .flatten()
            .flatten()
            .any(|target| {
                !rows.iter().any(|row| {
                    row.sensor.hardware_name == target.hardware_name
                        && row.sensor.sensor_name == target.sensor_name
                        && row
                            .sensor
                            .sensor_type
                            .eq_ignore_ascii_case(&target.sensor_type)
                })
            })
    }
}
fn relevant(s: &Sensor) -> bool {
    match s.sensor_type.as_str() {
        "Temperature" => !contains(
            &s.sensor_name.to_lowercase(),
            &["resolution", "limit", "warning", "critical"],
        ),
        "Fan" | "Control" => true,
        _ => false,
    }
}
fn contains(s: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| s.contains(k))
}
fn plausible(r: &Reading) -> bool {
    match r.sensor.sensor_type.as_str() {
        "Temperature" => r.value > 0. && r.value <= 150.,
        "Fan" => (0.0..=10000.).contains(&r.value),
        "Control" => (0.0..=100.).contains(&r.value),
        _ => false,
    }
}
fn metric(s: &Sensor, value: f32) -> Metric {
    let hardware = s.hardware_name.to_lowercase();
    let label = s.sensor_name.to_lowercase();
    let temp = s.sensor_type == "Temperature";
    let cpu = contains(&hardware, &["cpu", "ryzen", "intel"]);
    let gpu = contains(&hardware, &["nvidia", "geforce", "rtx", "radeon"]);
    let hot = label.contains("hot spot");
    let memory = contains(&label, &["memory", "junction"]);
    let name = if temp {
        if hot {
            "GPU HotSpot"
        } else if memory {
            "VRAM"
        } else if cpu {
            "CPU"
        } else if gpu {
            "GPU"
        } else {
            "Temp"
        }
    } else if s.sensor_type == "Fan" {
        if cpu {
            "CPU Fan"
        } else if gpu {
            "GPU Fan"
        } else {
            &s.sensor_name
        }
    } else if cpu {
        "CPU Fan%"
    } else if gpu {
        "GPU Fan%"
    } else {
        &s.sensor_name
    };
    let (unit, icon) = if !temp {
        if s.sensor_type == "Fan" {
            ("RPM", "fan")
        } else {
            ("%", "ctrl")
        }
    } else {
        (
            "°C",
            if hot {
                "hot"
            } else if memory {
                "vram"
            } else if contains(&hardware, &["memory", "dram", "dimm"]) {
                "dram"
            } else if contains(&hardware, &["ssd", "hdd", "nvme", "disk"]) {
                "disk"
            } else if cpu {
                "cpu"
            } else if gpu {
                "gpu"
            } else {
                "def"
            },
        )
    };
    let key = format!(
        "{}|{}|{}|{name}|{icon}",
        s.sensor_type, s.hardware_name, s.sensor_name
    );
    Metric {
        name: name.into(),
        key,
        unit: unit.into(),
        icon: Some(icon.into()),
        value: Some(value),
    }
}
fn snapshot(rows: &[Reading], sub: &Subscription) -> Snapshot {
    let catalog = sub.include_catalog || sub.selected_sensors.is_none();
    let mut out = Snapshot {
        ready: true,
        catalog_included: catalog,
        selection_applied: sub.selected_sensors.is_some(),
        ..Default::default()
    };
    let mut selected = vec![catalog; rows.len()];
    if !catalog && let Some(choices) = &sub.selected_sensors {
        for target in choices.iter().flatten() {
            let mut matches = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    r.sensor.sensor_name == target.sensor_name
                        && r.sensor
                            .sensor_type
                            .eq_ignore_ascii_case(&target.sensor_type)
                        && relevant(&r.sensor)
                })
                .peekable();
            let Some((first, row)) = matches.next() else {
                continue;
            };
            if row.sensor.hardware_name == target.hardware_name || matches.peek().is_none() {
                selected[first] = true;
            } else if let Some((index, _)) =
                matches.find(|(_, r)| r.sensor.hardware_name == target.hardware_name)
            {
                selected[index] = true;
            }
        }
    }
    for (row, show) in rows.iter().zip(selected) {
        let s = &row.sensor;
        if !relevant(s) {
            continue;
        }
        if show {
            out.sensors.push(s.clone());
        }
        if !plausible(row) {
            continue;
        }
        if show {
            out.metrics.push(metric(s, row.value));
        }
        if s.sensor_type == "Temperature" {
            match s.hardware_type.as_str() {
                "Cpu" if out.cpu_temperature.is_none() => out.cpu_temperature = Some(row.value),
                "GpuNvidia" | "GpuAmd" | "GpuIntel"
                    if out.gpu_temperature.is_none()
                        && !s.sensor_name.to_ascii_lowercase().contains("hot") =>
                {
                    out.gpu_temperature = Some(row.value)
                }
                _ => {}
            }
        }
    }
    out
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
fn run() -> Result<()> {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let folder = std::env::current_exe()?.with_file_name("provider");
    if mode == "--startup-probe" {
        let _provider = provider::Provider::new(&folder)?;
        println!("LibreHardwareMonitor binding ready");
        return Ok(());
    }
    if mode != "--stdio" {
        return Err("Expected --stdio".into());
    }
    let request: Message = wire::read(io::stdin().lock())?;
    let mut stdout = io::stdout().lock();
    if let Err((code, msg)) = request.validate(&[SUBSCRIBE]) {
        stdout.write_all(&wire::encode(&request.fail(code, msg))?)?;
        return Err(msg.into());
    }
    let Ok(sub) = serde_json::from_value::<Subscription>(request.payload.clone()) else {
        stdout.write_all(&wire::encode(&request.fail(6, "Invalid subscription."))?)?;
        return Err("Invalid subscription".into());
    };
    let interval =
        Duration::from_millis(sub.minimum_interval_milliseconds.clamp(500, 60000) as u64);
    let mut provider = provider::Provider::new(&folder)?;
    let mut rows = Vec::new();
    let mut scope = sub.scope();
    loop {
        let start = std::time::Instant::now();
        provider.read(scope, &mut rows)?;
        if scope == Scope::WithoutStorage && sub.missing_target(&rows) {
            scope = Scope::Full;
            provider.read(scope, &mut rows)?;
        }
        let frame = wire::encode(&request.reply(snapshot(&rows, &sub)))?;
        if let Err(e) = stdout.write_all(&frame).and_then(|_| stdout.flush()) {
            if e.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(e.into());
        }
        std::thread::sleep(interval.saturating_sub(start.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(hw: &str, name: &str, ty: &str, label: &str, value: f32) -> Reading {
        Reading {
            sensor: Sensor {
                hardware_type: hw.into(),
                hardware_name: name.into(),
                sensor_type: ty.into(),
                sensor_name: label.into(),
            },
            value,
        }
    }
    #[test]
    fn catalog_and_missing_devices_require_a_full_scan() {
        let rows = [row("Cpu", "Ryzen", "Temperature", "Package", 48.)];
        let mut sub = Subscription::default();
        assert_eq!(sub.scope(), Scope::Full);
        sub.selected_sensors = Some(vec![]);
        assert_eq!(sub.scope(), Scope::Summary);
        sub.include_catalog = true;
        assert_eq!(sub.scope(), Scope::Full);
        sub.include_catalog = false;
        sub.selected_sensors = Some(vec![None, Some(rows[0].sensor.clone())]);
        assert_eq!(sub.scope(), Scope::WithoutStorage);
        assert!(!sub.missing_target(&rows));
        assert!(sub.missing_target(&[]));
        sub.selected_sensors = Some(vec![Some(Sensor {
            hardware_name: "NVMe".into(),
            ..rows[0].sensor.clone()
        })]);
        assert!(sub.missing_target(&rows));
    }
    #[test]
    fn empty_selection_keeps_real_summary_without_hotspot_or_metadata() {
        let rows = [
            row("Cpu", "Ryzen", "Temperature", "Critical limit", 120.),
            row("Cpu", "Ryzen", "Temperature", "Package", 48.),
            row("GpuNvidia", "NVIDIA", "Temperature", "Hot Spot", 84.),
            row("GpuNvidia", "NVIDIA", "Temperature", "Core", 55.),
        ];
        let s = snapshot(
            &rows,
            &Subscription {
                selected_sensors: Some(vec![]),
                ..Default::default()
            },
        );
        assert!(s.ready && s.selection_applied && !s.catalog_included && s.sensors.is_empty());
        assert_eq!(s.cpu_temperature, Some(48.));
        assert_eq!(s.gpu_temperature, Some(55.));
        let s = snapshot(&rows, &Default::default());
        assert_eq!(s.metrics.len(), 3);
        assert_eq!(
            s.metrics[1].key,
            "Temperature|NVIDIA|Hot Spot|GPU HotSpot|hot"
        );
    }
    #[test]
    fn exact_match_or_unique_fallback_and_invalid_values_are_gaps() {
        let rows = [
            row("Cpu", "Intel", "Fan", "Fan 1", 1300.),
            row("GpuNvidia", "RTX", "Fan", "Fan 1", 1000.),
            row("Storage", "NVMe", "Temperature", "Temperature", f32::NAN),
            row("Cpu", "Ryzen", "Control", "Control 1", 0.),
        ];
        let mut targets = rows
            .iter()
            .map(|r| {
                Some(Sensor {
                    hardware_name: "old".into(),
                    ..r.sensor.clone()
                })
            })
            .collect::<Vec<_>>();
        let sub = |t| Subscription {
            selected_sensors: Some(t),
            ..Default::default()
        };
        let s = snapshot(&rows, &sub(targets.clone()));
        assert_eq!(s.sensors.len(), 2);
        assert_eq!(s.metrics.len(), 1);
        assert_eq!(s.metrics[0].key, "Control|Ryzen|Control 1|CPU Fan%|ctrl");
        targets[0] = Some(rows[0].sensor.clone());
        let s = snapshot(&rows, &sub(targets));
        assert_eq!(s.metrics.len(), 2);
        assert_eq!(s.metrics[0].value, Some(1300.));
        let gpu = snapshot(&rows, &sub(vec![Some(rows[1].sensor.clone())]));
        assert_eq!(gpu.metrics.len(), 1);
        assert_eq!(gpu.metrics[0].value, Some(1000.));
    }
}

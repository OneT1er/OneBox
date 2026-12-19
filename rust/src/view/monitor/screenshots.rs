//! Render public documentation with the real Windows controls and sample data.
//! No desktop capture, microphone, private history or local shortcut lists.
use super::*;
use crate::wire::{Metric, Sensor};
use windows::Win32::{
    Foundation::SIZE,
    System::Ole::{OleInitialize, OleUninitialize},
};

#[test]
#[ignore = "run scripts/screenshots.ps1 to regenerate README screenshots"]
fn render_readme() {
    unsafe {
        OleInitialize(None).unwrap();
    }
    render().unwrap();
    unsafe {
        OleUninitialize();
    }
}

fn render() -> windows::core::Result<()> {
    let dir = std::path::Path::new("../artifacts/readme");
    std::fs::create_dir_all(dir)?;
    let keys = [
        "Temperature|CPU|CPU Package|CPU|cpu",
        "Temperature|GPU|GPU Core|GPU|gpu",
        "Temperature|DDR5|DIMM 1|内存|dram",
        "Temperature|GPU|Memory Junction|显存|vram",
        "Fan|CPU|CPU Fan|散热器|fan",
        "Fan|SuperIO|Fan 2|机箱|fan",
        "Control|GPU|Fan Control|风扇|ctrl",
    ];
    let now = Instant::now();
    let mut monitor = Monitor {
        warn: 80.,
        critical: 95.,
        gap: 5.,
        ..Monitor::new(&keys.join(";"), None)
    };
    let mut snapshot = Snapshot {
        ready: true,
        catalog_included: true,
        ..Default::default()
    };
    let data = history::Data::default();
    for (i, ((tile, key), hardware)) in monitor
        .pinned
        .iter_mut()
        .chain(&mut monitor.rest)
        .zip(keys)
        .zip([
            "Cpu",
            "GpuNvidia",
            "Memory",
            "GpuNvidia",
            "Cpu",
            "SuperIO",
            "GpuNvidia",
        ])
        .enumerate()
    {
        let fields: Vec<_> = key.split('|').collect();
        let unit = ["°C", "°C", "°C", "°C", "RPM", "RPM", "%"][i];
        snapshot.sensors.push(Sensor {
            hardware_type: hardware.into(),
            sensor_type: fields[0].into(),
            hardware_name: fields[1].into(),
            sensor_name: fields[2].into(),
        });
        let mut series = history::Series {
            name: tile.name.clone(),
            icon: fields[4].into(),
            is_temp: i < 4,
            ..Default::default()
        };
        let end = crate::timestamp::now();
        for age in (0..=900).rev().step_by(3) {
            let t = age as f32;
            let phase = i as f32 * 1.6;
            let wave = (t / 30. + phase).sin() * 0.65
                + (t / 5.7 + phase).cos() * 0.21
                + (t * 2.83 + phase).sin() * 0.13;
            let load = if (235..580).contains(&age) { 1. } else { 0. };
            let value = [48., 43., 36., 49., 1050., 826., 35.][i]
                + [6., 5., 2., 4., 93., 65., 4.][i] * (wave + load * 2.);
            tile.push(now - std::time::Duration::from_secs(age), Some(value));
            series.times.push_back(end - age as i64);
            series.points.push_back(value);
        }
        snapshot.metrics.push(Metric {
            key: key.into(),
            name: tile.name.clone(),
            icon: Some(series.icon.clone()),
            unit: unit.into(),
            value: tile.value(),
        });
        if matches!(i, 0 | 1 | 2 | 4) {
            data.write().unwrap().series.insert(key.into(), series);
        }
    }
    let windows = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap());
    let launcher = crate::launcher::Launcher {
        paths: [
            "explorer.exe",
            r"System32\notepad.exe",
            r"System32\calc.exe",
            r"System32\charmap.exe",
            r"System32\Taskmgr.exe",
        ]
        .map(|app| windows.join(app).to_string_lossy().into_owned())
        .into(),
        ..Default::default()
    };
    let view = View {
        temp: true,
        audio: true,
        power: true,
        mem: true,
        monitor,
        launcher: Some(launcher),
        plans: ["平衡", "高性能", "节能"]
            .into_iter()
            .map(|s| Plan {
                id: Default::default(),
                name: s.into(),
                active: s == "平衡",
            })
            .collect(),
        devices: [("扬声器 (Realtek Audio)", 38), ("耳机 (USB Audio)", 40)]
            .into_iter()
            .map(|(s, vk)| Device {
                id: String::new(),
                name: s.into(),
                active: vk == 38,
                hotkey: Some((2 << 16) | vk),
            })
            .collect(),
        volume: Some((42, false)),
        memory: Some(Memory {
            total: 32 << 30,
            available: 20 << 30,
            percent: 38,
        }),
        cache: Some(8 << 30),
        tools: vec![
            (Action::Translate, "翻译", "Translate"),
            (Action::Trend, "趋势", "Performance"),
            (Action::Clipboard, "剪贴板", "Clipboard"),
            (Action::Gallery, "截图", "Gallery"),
        ],
        ..Default::default()
    };
    let panel = Panel::default();
    let size = SIZE {
        cx: (WIDTH * 2.) as i32,
        cy: (view.height(&panel) * 2.) as i32,
    };
    let mut c = Canvas::new(size)?;
    c.sync_icons(view.launcher.as_ref().unwrap());
    c.begin(size, 2.)?;
    view.draw(&c, &panel);
    c.finish_bmp(&dir.join("panel.bmp"))?;
    crate::settings::screenshot(dir, snapshot, &keys)?;
    crate::chart::preview(&dir.join("chart.bmp"), data)?;
    crate::studio::window::preview(dir)?;
    crate::app::preview_tray(dir)?;
    Ok(())
}

use crate::{prefs, wire::*};
use onebox::transport::Pipe;
use serde_json::{Value, json};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::System::Com::CoCreateGuid;
fn connect(command: i32, payload: Value) -> io::Result<(Pipe, Request<Value>)> {
    let id = unsafe { CoCreateGuid() }.map_err(io::Error::other)?;
    let request = Request {
        version: VERSION,
        request_id: format!("{id:?}").to_lowercase(),
        command,
        payload,
    };
    let mut pipe = Pipe::open(command == SUBSCRIBE)?;
    request.send(&mut pipe)?;
    pipe.deadline = Instant::now() + Duration::from_secs(15);
    Ok((pipe, request))
}

pub fn clean(flags: u8) -> io::Result<u64> {
    if flags == 0 {
        return Err(io::Error::other("未选择清理项目"));
    }
    let (pipe, req) = connect(CLEAN, json!({"flags":flags}))?;
    Ok(req.receive::<CleanResult>(pipe)?.freed_bytes)
}

pub fn cache() -> io::Result<u64> {
    let (pipe, req) = connect(MEMORY_LISTS, json!({}))?;
    let m = req.receive::<MemoryLists>(pipe)?;
    Ok(m.standby_bytes.saturating_add(m.modified_bytes))
}

fn subscription(metrics: &str, interval: u32) -> Value {
    let mut selected = Vec::new();
    for key in metrics.split(';') {
        let fields: Vec<_> = key.trim().split('|').collect();
        if fields.len() < 3 || fields[1].is_empty() || fields[2].is_empty() {
            continue;
        }
        let sensor = json!({"hardwareName":fields[1],"sensorName":fields[2],
            "sensorType":if fields[0].is_empty() {"Temperature"} else {fields[0]}});
        if !selected.contains(&sensor) {
            selected.push(sensor);
        }
    }
    json!({"selectedSensors":selected,"includeCatalog":false,
        "minimumIntervalMilliseconds":interval.clamp(500,60000)})
}

pub struct Subscription {
    rx: Receiver<Option<Snapshot>>,
    stop: Arc<AtomicBool>,
}
impl Subscription {
    pub fn try_recv(&self) -> Result<Option<Snapshot>, mpsc::TryRecvError> {
        self.rx.try_recv()
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
fn listen(
    stop: &Arc<AtomicBool>,
    sender: &SyncSender<Option<Snapshot>>,
    backoff: &mut u64,
) -> io::Result<()> {
    let payload = subscription(
        &prefs::get("Monitor.Metrics").unwrap_or_default(),
        prefs::number("Temp.IntervalMs").unwrap_or(1000),
    );
    let (mut pipe, req) = connect(SUBSCRIBE, payload)?;
    pipe.cancelled = Some(stop.clone());
    loop {
        pipe.deadline = Instant::now() + Duration::from_secs(75);
        let sample = req.receive::<Snapshot>(&mut pipe)?;
        if !sample.selection_applied || (sample.ready && sample.catalog_included) {
            return Err(io::Error::other("采集进程不支持已选传感器订阅"));
        }
        *backoff = 500;
        if sender.send(Some(sample)).is_err() {
            return Ok(());
        }
    }
}

// Only one subscription per GUI. On GUI exit the OS closes the pipe, and
// the relay terminates its private collector. No sensor access on UI thread.
pub fn monitor() -> Subscription {
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        let mut backoff = 500;
        while !cancelled.load(Ordering::Acquire) && listen(&cancelled, &tx, &mut backoff).is_err() {
            if tx.send(None).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(backoff));
            backoff = (backoff * 2).min(30_000);
        }
    });
    Subscription { rx, stop }
}
pub fn catalog() -> io::Result<Snapshot> {
    let (mut pipe, req) = connect(
        SUBSCRIBE,
        json!({"selectedSensors":[],"includeCatalog":true,"minimumIntervalMilliseconds":1000}),
    )?;
    let end = Instant::now() + Duration::from_secs(25);
    while Instant::now() < end {
        pipe.deadline = end;
        let sample = req.receive::<Snapshot>(&mut pipe)?;
        if sample.ready && sample.catalog_included {
            return Ok(sample);
        }
    }
    Err(io::Error::other("传感器目录暂不可用"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use onebox::transport::{trusted, user_sid};
    use std::{fs::File, os::windows::io::AsRawHandle};
    use windows::Win32::Foundation::HANDLE;
    #[test]
    fn selectors_keep_hardware_identity_but_not_display_overrides() {
        let value = subscription(
            "|CPU|核心|别名|ico;Temperature|CPU|核心;wrong;Fan|板|风扇",
            100,
        );
        assert_eq!(value["selectedSensors"].as_array().unwrap().len(), 2);
        assert_eq!(
            value["selectedSensors"][0],
            json!({"hardwareName":"CPU","sensorName":"核心","sensorType":"Temperature"})
        );
        assert_eq!(value["minimumIntervalMilliseconds"], 500);
        assert_eq!(subscription("", 70000)["selectedSensors"], json!([]));
    }
    #[test]
    #[ignore = "requires an installed OneBoxSvc in the current user session"]
    fn running_service_round_trip() {
        let lists = cache().unwrap();
        assert!(lists > 0);
        let (mut pipe, req) = connect(SUBSCRIBE, subscription("", 500)).unwrap();
        pipe.deadline = Instant::now() + Duration::from_secs(75);
        for _ in 0..2 {
            let snapshot = req.receive::<Snapshot>(&mut pipe).unwrap();
            assert!(snapshot.ready);
            println!(
                "Received snapshot, CPU present {} GPU present {}",
                snapshot.cpu_temperature.is_some(),
                snapshot.gpu_temperature.is_some()
            );
        }
    }
    #[test]
    #[ignore = "requires an installed OneBoxSvc in the current user session"]
    fn running_service_catalog() {
        let snapshot = catalog().unwrap();
        assert!(!snapshot.sensors.is_empty());
        assert!(
            snapshot
                .sensors
                .iter()
                .any(|s| s.sensor_type == "Temperature")
        );
        println!("Catalog returned {} sensors", snapshot.sensors.len());
    }
    #[test]
    fn current_user_is_not_the_system_service() {
        assert!(user_sid().unwrap().starts_with("S-1-"));
        let f = File::open("Cargo.toml").unwrap();
        assert!(!trusted(HANDLE(f.as_raw_handle())).unwrap_or(false));
    }
}

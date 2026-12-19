use crate::{prefs, wire::*};
use onebox::transport::{Pipe, Stop};
use serde_json::{Value, json};
use std::{
    io,
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::System::Com::CoCreateGuid;
fn request(command: i32, payload: Value) -> io::Result<Message> {
    let id = unsafe { CoCreateGuid() }.map_err(io::Error::other)?;
    Ok(Request {
        version: VERSION,
        request_id: format!("{id:?}").to_lowercase(),
        command,
        payload,
    })
}
fn connect(command: i32, payload: Value) -> io::Result<(Pipe, Request<Value>)> {
    let request = request(command, payload)?;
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

enum Source {
    Service(Pipe, Message),
    Local(onebox::collector::Collector),
}
impl Source {
    fn open(payload: Value) -> io::Result<Self> {
        if !prefs::installed() {
            return Self::local(payload);
        }
        let (pipe, request) = connect(SUBSCRIBE, payload)?;
        Ok(Self::Service(pipe, request))
    }
    fn local(payload: Value) -> io::Result<Self> {
        onebox::collector::Collector::start(request(SUBSCRIBE, payload)?).map(Self::Local)
    }
    fn receive(
        &mut self,
        deadline: Instant,
        stop: Option<&Arc<Stop>>,
    ) -> io::Result<Option<Snapshot>> {
        match self {
            Self::Service(pipe, request) => {
                pipe.cancelled = stop.cloned();
                pipe.deadline = deadline;
                request.receive(pipe).map(Some)
            }
            Self::Local(collector) => {
                collector.next_while(deadline, || !stop.is_some_and(|s| s.is_set()))
            }
        }
    }
}
pub struct Subscription {
    rx: Receiver<Option<Snapshot>>,
    stop: Option<Arc<Stop>>,
}
impl Subscription {
    pub fn try_recv(&self) -> Result<Option<Snapshot>, mpsc::TryRecvError> {
        self.rx.try_recv()
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            stop.signal();
        }
    }
}
fn listen(
    stop: &Arc<Stop>,
    sender: &SyncSender<Option<Snapshot>>,
    backoff: &mut u32,
    catalog: bool,
) -> io::Result<()> {
    let payload = if catalog {
        catalog_request()
    } else {
        subscription(
            &prefs::get("Monitor.Metrics").unwrap_or_default(),
            prefs::number("Temp.IntervalMs").unwrap_or(1000),
        )
    };
    let mut source = Source::open(payload)?;
    while let Some(sample) = source.receive(Instant::now() + Duration::from_secs(75), Some(stop))? {
        if (!catalog && !sample.selection_applied)
            || (sample.ready && sample.catalog_included != catalog)
        {
            return Err(io::Error::other("采集进程不支持已选传感器订阅"));
        }
        *backoff = 500;
        if sender.send(Some(sample)).is_err() {
            return Ok(());
        }
    }
    Ok(())
}

// The performance page and its picker share one cancellable catalog stream.
pub fn monitor() -> Subscription {
    subscribe(false)
}
pub fn preview() -> Subscription {
    subscribe(true)
}
fn subscribe(catalog: bool) -> Subscription {
    let (tx, rx) = mpsc::sync_channel(8);
    let Ok(event) = Stop::new() else {
        let _ = tx.send(None);
        return Subscription { rx, stop: None };
    };
    let stop = Arc::new(event);
    let cancelled = stop.clone();
    thread::spawn(move || {
        let mut backoff = 500;
        while !cancelled.is_set() && listen(&cancelled, &tx, &mut backoff, catalog).is_err() {
            if tx.send(None).is_err() || cancelled.wait(backoff) {
                break;
            }
            backoff = (backoff * 2).min(30_000);
        }
    });
    Subscription {
        rx,
        stop: Some(stop),
    }
}
fn catalog_request() -> Value {
    json!({"selectedSensors":[],"includeCatalog":true,"minimumIntervalMilliseconds":500})
}
fn read_catalog(mut source: Source) -> io::Result<Snapshot> {
    let end = Instant::now() + Duration::from_secs(25);
    while let Some(sample) = source.receive(end, None)? {
        if sample.ready && sample.catalog_included {
            return Ok(sample);
        }
    }
    Err(io::Error::other("传感器目录暂不可用"))
}
pub fn local_probe() -> io::Result<()> {
    let catalog = read_catalog(Source::local(catalog_request())?)?;
    let selection = catalog
        .metrics
        .iter()
        .map(|m| m.key.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let mut source = Source::local(subscription(&selection, 500))?;
    let stop = Arc::new(Stop::new().map_err(io::Error::other)?);
    for _ in 0..2 {
        let sample = source
            .receive(Instant::now() + Duration::from_secs(25), Some(&stop))?
            .ok_or_else(|| io::Error::other("采集异常中止"))?;
        if !sample.ready || sample.catalog_included || !sample.selection_applied {
            return Err(io::Error::other("本地监控订阅失败"));
        }
        println!(
            "Local collector: {} sensors, {} selected readings",
            catalog.sensors.len(),
            sample.metrics.len()
        );
    }
    stop.signal();
    if source.receive(Instant::now(), Some(&stop))?.is_some() {
        return Err(io::Error::other("本地监控未取消"));
    }
    Ok(())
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
        // Reproduce opening settings while the panel is recording its own selection.
        let monitor = monitor();
        let catalog_stream = preview();
        let deadline = Instant::now() + Duration::from_secs(25);
        let ready = |stream: &Subscription| loop {
            let value = stream
                .rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            if let Some(snapshot) = value
                && snapshot.ready
            {
                break snapshot;
            }
        };
        let selected = ready(&monitor);
        assert!(!selected.catalog_included);
        let snapshot = ready(&catalog_stream);
        assert!(snapshot.catalog_included);
        assert!(ready(&catalog_stream).catalog_included);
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

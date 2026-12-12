//! Persistent, timestamped hardware and foreground history. All file I/O and
//! process queries stay off the UI thread, including legacy JSON migration.
use crate::{
    desktop, prefs, storage,
    timestamp::{self, now},
    wire::Snapshot,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const MAX: usize = 86400 * 2;
const PERF: &str = "OneBox.perfhistory.json";
const APPS: &str = "OneBox.foreground.json";
const MISSING: i64 = i64::MIN;
#[derive(Deserialize)]
#[serde(untagged)]
enum Stamp {
    String(String),
    Seconds(i64),
    Empty,
}
impl Stamp {
    fn value(self) -> Option<i64> {
        match self {
            Self::String(s) => timestamp::parse(&s),
            Self::Seconds(t) if (-62135596800..=253402300799).contains(&t) => Some(t),
            _ => None,
        }
    }
}
#[derive(Default, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default, deserialize_with = "nullable")]
    pub icon: String,
    pub is_temp: bool,
    pub points: VecDeque<f32>,
    #[serde(default, deserialize_with = "timestamps")]
    pub times: VecDeque<i64>,
}
fn nullable<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}
fn timestamps<'de, D: Deserializer<'de>>(d: D) -> Result<VecDeque<i64>, D::Error> {
    Ok(Vec::<Stamp>::deserialize(d)?
        .into_iter()
        .map(|s| s.value().unwrap_or(MISSING))
        .collect())
}
impl Series {
    fn normalize(&mut self, mtime: i64) {
        let len = self.points.len();
        self.times.resize(len, MISSING);
        for (i, t) in self.times.iter_mut().enumerate() {
            if *t == MISSING {
                *t = mtime - (len - 1 - i) as i64;
            }
        }
        let skip = len.saturating_sub(MAX);
        self.times.drain(..skip);
        self.points.drain(..skip);
    }
    fn push(&mut self, time: i64, point: f32) {
        if self.points.len() >= MAX {
            self.times.pop_front();
            self.points.pop_front();
        }
        self.times.push_back(time);
        self.points.push_back(point);
    }
}
#[derive(Clone)]
pub struct Segment {
    pub start: i64,
    pub end: i64,
    pub exe: String,
}
#[derive(Deserialize, Serialize)]
struct AppFile {
    time: String,
    end: Option<String>,
    exe: String,
}
#[derive(Clone, Default)]
pub struct State {
    pub series: BTreeMap<String, Series>,
    pub apps: VecDeque<Segment>,
    new_session: bool,
    dirty: bool,
}
struct Sample {
    key: String,
    name: String,
    icon: String,
    temp: bool,
    value: f32,
}
struct Batch(i64, Vec<Sample>);
impl State {
    fn sample(&mut self, Batch(at, values): Batch) {
        for item in values {
            let series = self.series.entry(item.key).or_default();
            series.name = item.name;
            series.icon = item.icon;
            series.is_temp = item.temp;
            series.push(at, item.value);
            self.dirty = true;
        }
    }
    fn foreground(&mut self, t: i64, exe: String) {
        self.dirty = true;
        while self.apps.front().is_some_and(|e| e.end < t - 86400) {
            self.apps.pop_front();
        }
        while self.apps.back().is_some_and(|e| e.start > t) {
            self.apps.pop_back();
            self.new_session = true;
        }
        if let Some(last) = self.apps.back_mut() {
            if !self.new_session && last.end + 2 >= t && last.exe.eq_ignore_ascii_case(&exe) {
                last.end = t + 2;
                return;
            }
            last.end = last.end.min(t);
        }
        self.new_session = false;
        self.apps.push_back(Segment {
            start: t,
            end: t + 2,
            exe,
        });
        if self.apps.len() > 43200 {
            self.apps.pop_front();
        }
    }
    fn load(dir: &Path, legacy: &[PathBuf]) -> Self {
        let mut state = Self {
            new_session: true,
            ..Default::default()
        };
        let dirs = std::iter::once(dir).chain(legacy.iter().map(|p| p.as_path()));
        for folder in dirs {
            if let Some((mut data, modified)) =
                read_valid::<BTreeMap<String, Series>>(&folder.join(PERF))
            {
                for s in data.values_mut() {
                    s.normalize(modified)
                }
                state.series = data;
                break;
            }
        }
        if let Some((data, _)) = read_valid::<Vec<AppFile>>(&dir.join(APPS)) {
            for row in data.into_iter().rev().take(43200) {
                if let Some((start, end)) =
                    timestamp::parse(&row.time).zip(row.end.as_deref().and_then(timestamp::parse))
                    && end > start
                {
                    state.apps.push_front(Segment {
                        start,
                        end,
                        exe: row.exe,
                    });
                }
            }
        }
        state
    }
    fn save(&self, dir: &Path) -> windows::core::Result<()> {
        if !self.series.is_empty() {
            save_json(&dir.join(PERF), &self.series)?;
        }
        if !self.apps.is_empty() {
            let entries: Vec<_> = self
                .apps
                .iter()
                .map(|e| AppFile {
                    time: timestamp::iso(e.start),
                    end: Some(timestamp::iso(e.end)),
                    exe: e.exe.clone(),
                })
                .collect();
            save_json(&dir.join(APPS), &entries)?;
        }
        Ok(())
    }
}
fn read_valid<T: serde::de::DeserializeOwned>(path: &Path) -> Option<(T, i64)> {
    for file in [path.to_path_buf(), path.with_extension("json.bak")] {
        if let Ok(data) = fs::read(&file)
            && let Ok(value) =
                serde_json::from_slice::<T>(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data))
        {
            let modified = file
                .metadata()
                .and_then(|m| m.modified())
                .map_or_else(|_| now(), timestamp::secs);
            return Some((value, modified));
        }
    }
    None
}
fn save_json(path: &Path, data: &impl Serialize) -> windows::core::Result<()> {
    use std::io::{BufWriter, Write};
    if path.try_exists()? {
        let old = fs::read(path)?;
        let content = old.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&old);
        let valid = serde_json::from_slice::<serde::de::IgnoredAny>(content).is_ok();
        let backup = path.with_extension(if valid { "json.bak" } else { "json.corrupt" });
        storage::atomic_write(&backup, &old)?;
    }
    storage::atomic_stream(path, |file| {
        let mut output = BufWriter::with_capacity(65536, file);
        serde_json::to_writer(&mut output, data)?;
        output.flush()
    })
}
pub type Data = Arc<Mutex<State>>;
pub struct History {
    pub data: Data,
    sender: Option<SyncSender<Batch>>,
    worker: Option<JoinHandle<()>>,
    selected: Vec<String>,
}
pub fn matches(key: &str, other: &str) -> bool {
    let mut a = key.split('|');
    let mut b = other.split('|');
    (0..3).all(|_| match (a.next(), b.next()) {
        (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
        _ => false,
    })
}
pub fn resolve<'a>(key: &str, snapshot: &'a Snapshot) -> Option<&'a crate::wire::Metric> {
    if let Some(exact) = snapshot.metrics.iter().find(|m| matches(key, &m.key)) {
        return Some(exact);
    }
    // DIMM model names may change after a reboot. Only rebind an unambiguous sensor.
    let mut parts = key.split('|');
    let kind = parts.next()?;
    let name = parts.nth(1)?;
    let mut candidates = snapshot.metrics.iter().filter(|m| {
        let mut f = m.key.split('|');
        f.next().is_some_and(|v| v.eq_ignore_ascii_case(kind)) && f.nth(1) == Some(name)
    });
    let found = candidates.next()?;
    candidates.next().is_none().then_some(found)
}
impl History {
    pub fn reload_metrics(&mut self) {
        self.selected = prefs::get("Monitor.Metrics")
            .unwrap_or_default()
            .split(';')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    pub fn new(persist: bool) -> Self {
        let data = Data::default();
        let mut history = Self {
            data: data.clone(),
            sender: None,
            worker: None,
            selected: prefs::get("Monitor.Metrics")
                .unwrap_or_default()
                .split(';')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        };
        if !persist {
            return history;
        }
        let (tx, rx) = mpsc::sync_channel(60);
        history.sender = Some(tx);
        history.worker = Some(thread::spawn(move || {
            let local = storage::local_data().ok();
            let dir = local.as_ref().map(|d| d.join("OneT1er/OneBox"));
            if let (Some(folder), Some(local)) = (&dir, local) {
                let mut legacy = vec![local.join("OneBox"), local.join("OneBox/current")];
                if let Ok(path) = std::env::current_exe()
                    && let Some(root) = path.parent()
                {
                    legacy.insert(0, root.into())
                }
                let loaded = State::load(folder, &legacy);
                *data.lock().unwrap() = loaded;
            }
            let mut next = Instant::now();
            let mut saved = Instant::now();
            loop {
                let mut stop = false;
                match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(batch) => data.lock().unwrap().sample(batch),
                    Err(RecvTimeoutError::Timeout) => (),
                    Err(RecvTimeoutError::Disconnected) => stop = true,
                }
                if !stop && Instant::now() >= next {
                    let exe = desktop::exe_name(unsafe { GetForegroundWindow() })
                        .map(|(_, name)| name)
                        .unwrap_or_default();
                    data.lock().unwrap().foreground(now(), exe);
                    next = Instant::now() + Duration::from_secs(2);
                }
                if (stop || saved.elapsed() >= Duration::from_secs(60))
                    && let Some(folder) = &dir
                {
                    let copy = {
                        let mut state = data.lock().unwrap();
                        if stop && let Some(last) = state.apps.back_mut() {
                            last.end = last.end.min(now());
                        }
                        state.dirty.then(|| state.clone())
                    };
                    if let Some(copy) = copy
                        && copy.save(folder).is_ok()
                    {
                        data.lock().unwrap().dirty = false;
                    }
                    saved = Instant::now();
                }
                if stop {
                    break;
                }
            }
        }));
        history
    }
    pub fn record(&self, snapshot: &Snapshot) {
        let mut items = Vec::new();
        let configured = self
            .selected
            .iter()
            .filter_map(|key| resolve(key, snapshot).map(|m| (key, m)));
        let defaults = snapshot
            .metrics
            .iter()
            .filter(|_| self.selected.is_empty())
            .map(|m| (&m.key, m));
        for (key, m) in configured.chain(defaults) {
            let Some(value) = m.value.filter(|v| v.is_finite()) else {
                continue;
            };
            if m.key.is_empty() || !matches!(m.unit.as_str(), "°C" | "℃" | "RPM") {
                continue;
            }
            let mut fields = key.split('|').skip(3);
            let name = fields.next().filter(|v| !v.is_empty()).unwrap_or(&m.name);
            let icon = fields.next().or(m.icon.as_deref()).unwrap_or("def");
            items.push(Sample {
                key: key.clone(),
                name: name.into(),
                icon: icon.into(),
                temp: m.unit != "RPM",
                value,
            });
        }
        if self.selected.is_empty() && items.is_empty() {
            for (name, value) in [
                ("CPU", snapshot.cpu_temperature),
                ("GPU", snapshot.gpu_temperature),
            ] {
                if let Some(value) = value {
                    items.push(Sample {
                        key: name.into(),
                        name: name.into(),
                        icon: name.to_lowercase(),
                        temp: true,
                        value,
                    })
                }
            }
        }
        let batch = Batch(now(), items);
        if let Some(tx) = &self.sender {
            let _ = tx.try_send(batch);
        } else {
            self.data.lock().unwrap().sample(batch);
        }
    }
}
impl Drop for History {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_timestamps_are_backfilled() {
        let mut s: Series =
            serde_json::from_str(r#"{"isTemp":true,"points":[1,2,3,4],"times":[5,"6",null]}"#)
                .unwrap();
        s.normalize(100);
        assert_eq!(s.times, [5, 6, 99, 100]);
        let mut state = State::default();
        state.foreground(10, "a".into());
        state.foreground(12, "a".into());
        state.foreground(30, "a".into());
        assert_eq!(state.apps.len(), 2);
        assert_eq!(state.apps[0].end, 14);
        state.foreground(20, "b".into());
        assert_eq!(state.apps[1].start, 20);
    }
    #[test]
    fn legacy_file_and_backup_recovery() {
        let path = std::env::temp_dir().join(format!("onebox-history-{:?}", unsafe {
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        }));
        fs::create_dir(&path).unwrap();
        let file = path.join(PERF);
        fs::write(&file,br#"{"cpu":{"name":"CPU","icon":null,"isTemp":true,"points":[42.5,44],"times":["2020-01-01T00:00:00Z","1577836801"]}}"#).unwrap();
        let mut history = State::load(&path, &[]);
        assert_eq!(history.series["cpu"].times, [1577836800, 1577836801]);
        history.foreground(1577836800, "demo".into());
        history.save(&path).unwrap();
        fs::write(&file, b"{bad").unwrap();
        let recovered = State::load(&path, &[]);
        assert_eq!(recovered.series["cpu"].points, [42.5, 44.]);
        assert_eq!(recovered.apps[0].exe, "demo");
        recovered.save(&path).unwrap();
        assert_eq!(
            fs::read(file.with_extension("json.corrupt")).unwrap(),
            b"{bad"
        );
        for entry in fs::read_dir(&path).unwrap() {
            fs::remove_file(entry.unwrap().path()).unwrap();
        }
        fs::remove_dir(path).unwrap();
    }
}

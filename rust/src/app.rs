use crate::{
    audio, clipboard,
    desktop::*,
    drawing::Canvas,
    machine, modules,
    panel::{self, Panel},
    prefs, screenshot, service, theme, translate,
    view::{self, Action, Hit, View},
};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::Threading::{CreateEventW, WaitForSingleObject},
        UI::{
            Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, Result},
};

mod tray_menu;
#[cfg(test)]
pub(crate) use tray_menu::preview as preview_tray;

enum Event {
    ServiceReady(Result<bool>),
    Tray(Command),
    Dropped(Vec<String>),
    StudioOptions,
    Settings(crate::settings::Notification),
    Screenshot(screenshot::Report),
    Region(Result<Option<Vec<u8>>>),
    Translated(translate::Outcome),
    Plans(Vec<machine::Plan>),
    Power(bool),
    Cache(Option<u64>),
    Clean(std::io::Result<u64>),
}
#[derive(Clone)]
enum Command {
    Studio,
    CheckUpdate,
    Settings(usize),
    Startup,
    Hidden,
    HideDevice(String, bool),
    DeviceShortcut(String),
    ClearDeviceKey(String),
    Region,
    Translate,
    TranslateText,
    TranslateImage,
    Clipboard(bool),
    Show,
    Exit,
    Lock,
    Top,
    Auto,
    ExpandManual,
    Toggle,
    Clean,
    CleanOption(usize),
    Options,
    PowerOptions,
    SoundOptions,
    Plan(GUID),
    Device(String),
    Refresh,
    Themes,
    Theme(&'static str),
    /// Save this card order.
    Arrange(String),
    /// Turn one module off on the floating window.
    HideModule(&'static str),
}
enum Drag {
    Window(i32, i32),
    Volume,
}

const MODULE_TAB: usize = 1;

/// Position of the saved theme in `theme::CHOICES`.
fn theme_choice() -> usize {
    let saved = prefs::get(theme::PREF);
    theme::CHOICES
        .iter()
        .position(|(value, _, _)| Some(*value) == saved.as_deref())
        .unwrap_or(0)
}

pub struct App {
    drop_target: Option<crate::launcher::Registration>,
    updates: crate::updates::Updates,
    starting_service: bool,
    shooting: Arc<AtomicBool>,
    watch: Option<screenshot::Watch>,
    toast: Option<HWND>,
    history: crate::history::History,
    hwnd: HWND,
    panel: Panel,
    view: View,
    canvas: Option<Canvas>,
    hits: Vec<Hit>,
    audio: Option<audio::Audio>,
    tray: Option<Tray>,
    keys: Hotkeys,
    outputs: Vec<audio::Device>,
    activate: Option<HANDLE>,
    clipboard: Option<clipboard::HistoryWorker>,
    translating: bool,
    selecting: bool,
    sensors: Option<service::Subscription>,
    sender: Sender<Event>,
    events: Receiver<Event>,
    drag: Option<Drag>,
    inside: bool,
    visible: bool,
    scale: f32,
    user_scale: Option<f32>,
    last_refresh: Instant,
    last_slow: Instant,
    last_cache: Instant,
    last_clean: Instant,
    cleaning: bool,
    cache_pending: bool,
    plans_pending: bool,
    smoke: Option<PathBuf>,
    start: Instant,
    smoke_step: u8,
}

impl App {
    pub fn new(hwnd: HWND, smoke: Option<PathBuf>, with_service: bool) -> Self {
        let mut panel = Panel::default();
        panel.topmost = prefs::enabled("Topmost", false) && smoke.is_none();
        panel.locked = prefs::enabled("LockPosition", false);
        panel.auto = prefs::enabled("AutoCollapse", true);
        panel.delay = Duration::from_secs(
            prefs::number::<u64>("AutoCollapseDelay")
                .unwrap_or(8)
                .min(86400),
        );
        panel.expand_manual = prefs::enabled("AutoExpandAfterManual", false);
        let (sender, events) = mpsc::channel();
        let now = Instant::now();
        let view = View::load();
        let audio = if view.audio {
            audio::Audio::new().ok()
        } else {
            None
        };
        let sensors = if smoke.is_some() {
            with_service.then(service::preview)
        } else {
            (view.temp && with_service).then(service::monitor)
        };
        if view.mem && with_service {
            let tx = sender.clone();
            thread::spawn(move || {
                let _ = tx.send(Event::Cache(service::cache().ok()));
            });
        }
        Self {
            drop_target: None,
            updates: Default::default(),
            starting_service: false,
            shooting: Arc::default(),
            watch: None,
            toast: None,
            history: crate::history::History::new(view.temp && smoke.is_none()),
            hwnd,
            panel,
            view,
            canvas: None,
            hits: vec![],
            audio,
            tray: None,
            keys: Hotkeys,
            outputs: Vec::new(),
            activate: None,
            clipboard: None,
            translating: false,
            selecting: false,
            sensors,
            sender,
            events,
            drag: None,
            inside: false,
            visible: true,
            scale: 1.,
            user_scale: prefs::number("WindowScale.Factor"),
            last_refresh: now,
            last_slow: now,
            last_cache: now,
            last_clean: now,
            cleaning: false,
            cache_pending: false,
            plans_pending: false,
            smoke,
            start: now,
            smoke_step: 0,
        }
    }

    pub fn init(&mut self) -> Result<()> {
        if self.smoke.is_none() {
            let sender = self.sender.clone();
            crate::settings::attach(self.hwnd, move |action| {
                let _ = sender.send(Event::Settings(action));
            });
            self.updates.start(false);
            if let Some(studio) = &self.view.studio {
                studio.borrow_mut().initialize();
            }
            let sender = self.sender.clone();
            match screenshot::Watch::start(self.shooting.clone(), move |result| {
                let _ = sender.send(Event::Screenshot(result));
            }) {
                Ok(watch) => self.watch = watch,
                Err(_) => self.note("外部截图目录不可用"),
            }
            self.activate = Some(unsafe { CreateEventW(None, false, false, crate::ACTIVATE)? });
            if prefs::module("Clipboard") {
                match clipboard::HistoryWorker::start() {
                    Ok(worker) => self.clipboard = Some(worker),
                    Err(_) => self.note("未能加载剪贴板历史，原文件已保留"),
                }
            }
            self.tray = Tray::new(self.hwnd).ok();
            self.sync_drop_target();
        }
        self.refresh_slow();
        self.refresh_readings();
        self.position(true)?;
        self.topmost()?;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            if SetTimer(Some(self.hwnd), 1, 200, None) == 0 {
                return Err(windows::core::Error::from_thread());
            }
        }
        if self.smoke.is_none() {
            self.panel.leave(Instant::now());
            unsafe {
                SetTimer(Some(self.hwnd), 2, 60000, None);
            }
        }
        Ok(())
    }

    fn dimensions(&mut self) -> SIZE {
        let monitor = monitor(self.hwnd).rcMonitor;
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        self.scale = panel::scale(
            dpi,
            monitor.right - monitor.left,
            monitor.bottom - monitor.top,
            self.user_scale,
        );
        SIZE {
            cx: (panel::WIDTH * self.scale).round() as i32,
            cy: (self.view.height(&self.panel) * self.scale).round() as i32,
        }
    }

    fn position(&mut self, initial: bool) -> Result<()> {
        let size = self.dimensions();
        let mut point = POINT::default();
        let wa = monitor(self.hwnd).rcWork;
        let current = bounds(self.hwnd);
        let ratio = unsafe { GetDpiForWindow(self.hwnd) } as f32 / 96.;
        let saved = prefs::number::<f32>("Left")
            .zip(prefs::number::<f32>("Top"))
            .filter(|(x, y)| x.is_finite() && y.is_finite() && x.abs() < 1e6 && y.abs() < 1e6);
        if initial
            && self.smoke.is_none()
            && let Some((left, top)) = saved
        {
            point.x = (left * ratio).round() as i32;
            point.y = (top * ratio).round() as i32;
        } else if initial {
            point.x = wa.right - size.cx - 24;
            point.y = wa.bottom - size.cy - 24;
        } else {
            point.x = current.left;
            point.y = current.top;
        }
        let target = RECT {
            left: point.x,
            top: point.y,
            right: point.x + size.cx,
            bottom: point.y + size.cy,
        };
        if unsafe { MonitorFromRect(&target, MONITOR_DEFAULTTONULL) }.is_invalid() {
            point = POINT {
                x: wa.right - size.cx - 24,
                y: wa.bottom - size.cy - 24,
            };
        }
        self.paint_at(point, size)
    }
    fn paint_at(&mut self, point: POINT, size: SIZE) -> Result<()> {
        if self.canvas.is_none() {
            self.canvas = Some(Canvas::new(size)?);
        }
        let canvas = self.canvas.as_mut().unwrap();
        if self.panel.expanded()
            && let Some(launcher) = &mut self.view.launcher
        {
            launcher.web.update(&launcher.paths, self.smoke.is_none());
            canvas.sync_icons(launcher);
        }
        canvas.begin(size, self.scale)?;
        self.hits = self.view.draw(canvas, &self.panel);
        canvas.present(self.hwnd, point)
    }
    fn repaint(&mut self) {
        if !self.visible {
            return;
        }
        let size = self.dimensions();
        let old = bounds(self.hwnd);
        let work = monitor(self.hwnd).rcWork;
        let top = if old.bottom - old.top == size.cy {
            old.top
        } else {
            panel::anchored_top(old.bottom, size.cy, work.top, work.bottom)
        };
        let point = POINT {
            x: old.left,
            y: top,
        };
        if self.paint_at(point, size).is_err() {
            self.canvas = None;
            let _ = self.paint_at(point, size);
        }
    }
    fn save_position(&self) {
        if self.smoke.is_some() {
            return;
        }
        let r = bounds(self.hwnd);
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f64;
        let _ = prefs::set("Left", r.left as f64 * 96. / dpi);
        let _ = prefs::set("Top", r.top as f64 * 96. / dpi);
    }
    fn topmost(&self) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(if self.panel.topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                }),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        }
    }
    fn note(&mut self, message: impl Into<String>) {
        self.view.status = Some((Instant::now(), message.into()));
    }
    fn refresh_slow(&mut self) {
        if self.view.power && !self.plans_pending {
            self.plans_pending = true;
            let tx = self.sender.clone();
            thread::spawn(move || {
                let _ = tx.send(Event::Plans(machine::plans().unwrap_or_default()));
            });
        }
        if self.view.audio {
            if self.audio.is_none() {
                self.audio = audio::Audio::new().ok();
            }
            if let Some(audio) = &mut self.audio {
                self.outputs = audio.all_devices().unwrap_or_default();
                self.view.devices = self
                    .outputs
                    .iter()
                    .filter(|d| !prefs::hidden(&d.name))
                    .cloned()
                    .collect();
            }
        }
        if self.smoke.is_none()
            && !self
                .keys
                .refresh(self.hwnd, &self.outputs, self.view.studio.as_ref())
        {
            self.note("部分热键已被占用");
        }
        self.last_slow = Instant::now();
    }
    fn refresh_readings(&mut self) {
        if self.view.mem {
            self.view.memory = machine::memory().ok();
        }
        if self.view.audio {
            self.view.volume = self.audio.as_ref().and_then(audio::Audio::volume);
        }
        self.last_refresh = Instant::now();
    }
    fn auto_clean(&mut self) {
        if !self.view.mem || self.smoke.is_some() || !prefs::enabled("AutoCleanEnabled", false) {
            return;
        }
        let minutes = prefs::number::<f64>("AutoCleanMinutes")
            .filter(|n| *n > 0.)
            .unwrap_or(30.);
        let threshold = prefs::number::<f64>("AutoCleanThreshold")
            .filter(|n| *n > 0.)
            .unwrap_or(80.);
        let by_time = prefs::enabled("AutoCleanByTime", true)
            && self.last_clean.elapsed().as_secs_f64() >= minutes * 60.;
        let by_usage = prefs::enabled("AutoCleanByThreshold", true)
            && self
                .view
                .memory
                .is_some_and(|m| m.percent as f64 >= threshold);
        if by_time || by_usage {
            self.clean(true);
        }
    }
    fn clean(&mut self, auto: bool) {
        if self.cleaning || self.smoke.is_some() {
            return;
        }
        let mut flags = machine::saved_flags();
        if auto {
            flags = machine::auto_flags(flags, prefs::enabled("AutoCleanAllowFreezes", false));
        }
        if flags == 0 {
            if !auto {
                self.note("未选择清理项目");
            }
            return;
        }
        self.cleaning = true;
        self.last_clean = Instant::now();
        self.note("正在清理内存…");
        let tx = self.sender.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Clean(service::clean(flags)));
        });
    }

    fn sync_drop_target(&mut self) {
        let active = self.view.launcher.is_some();
        if !active {
            self.drop_target = None;
        } else if self.drop_target.is_none() {
            let tx = self.sender.clone();
            self.drop_target = crate::launcher::Registration::new(self.hwnd, move |items| {
                tx.send(Event::Dropped(items)).is_ok()
            })
            .ok();
        }
        unsafe {
            windows::Win32::UI::Shell::DragAcceptFiles(
                self.hwnd,
                active && self.drop_target.is_none(),
            );
        }
    }
    fn apply_settings(&mut self, keys: &[String]) -> Result<()> {
        if keys.is_empty() || self.smoke.is_some() {
            return Ok(());
        }
        let changed = |key: &str| keys.iter().any(|s| s == key);
        let mut next = View::load();
        if let Some(studio) = &self.view.studio {
            if let Some(reloaded) = &next.studio {
                studio.borrow_mut().config.auto_start_audio =
                    reloaded.borrow().config.auto_start_audio;
                next.studio = Some(studio.clone());
            } else {
                let windows = {
                    let mut studio = studio.borrow_mut();
                    studio.stop();
                    [studio.equalizer.take(), studio.window.take()]
                };
                for hwnd in windows.into_iter().flatten() {
                    crate::windows_ui::close(hwnd);
                }
            }
        } else if let Some(studio) = &next.studio {
            studio.borrow_mut().initialize();
        }
        if self.view.temp != next.temp {
            self.history = crate::history::History::new(next.temp);
        } else {
            next.keep_monitor(
                &mut self.view,
                changed("Monitor.Metrics")
                    || changed("Metrics.Pinned")
                    || changed("Temp.WarnC")
                    || changed("Temp.CriticalC")
                    || changed("Temp.IntervalMs"),
            );
            if changed("Monitor.Metrics") {
                self.history.reload_metrics();
            }
        }
        if self.view.temp != next.temp || changed("Temp.IntervalMs") || changed("Monitor.Metrics") {
            self.sensors = next.temp.then(service::monitor);
        }
        if next.power {
            next.plans = std::mem::take(&mut self.view.plans);
        }
        if next.mem {
            next.cache = self.view.cache;
        }
        if !next.audio {
            self.outputs.clear();
            self.audio = None;
        }
        self.view = next;
        self.user_scale = prefs::number("WindowScale.Factor");
        self.panel.topmost = prefs::enabled("Topmost", false);
        self.panel.locked = prefs::enabled("LockPosition", false);
        self.panel.auto = prefs::enabled("AutoCollapse", true);
        self.panel.delay = Duration::from_secs(
            prefs::number::<u64>("AutoCollapseDelay")
                .unwrap_or(8)
                .min(86400),
        );
        self.panel.expand_manual = prefs::enabled("AutoExpandAfterManual", false);
        if !self.inside {
            self.panel.leave(Instant::now());
        }
        self.topmost()?;
        if changed("App.FontFamily") {
            self.canvas = None;
        }
        if changed(theme::PREF) {
            // The settings window may have activated the theme already.
            theme::reload();
            crate::windows_ui::redraw_all();
        }
        self.sync_drop_target();
        if changed("UI.ShowClipboard") {
            self.clipboard = if prefs::module("Clipboard") {
                Some(clipboard::HistoryWorker::start()?)
            } else {
                None
            };
        }
        if keys.iter().any(|k| k.starts_with("Screenshot.")) {
            self.watch = None;
            let sender = self.sender.clone();
            self.watch = screenshot::Watch::start(self.shooting.clone(), move |r| {
                let _ = sender.send(Event::Screenshot(r));
            })?;
        }
        self.refresh_slow();
        self.refresh_readings();
        Ok(())
    }
    pub fn ensure_service(&mut self) {
        if self.starting_service || self.updates.applying || self.smoke.is_some() {
            return;
        }
        self.starting_service = true;
        let tx = self.sender.clone();
        thread::spawn(move || {
            use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
            let initialized = unsafe { OleInitialize(None) }.is_ok();
            let result = crate::updates::ensure_service();
            if initialized {
                unsafe { OleUninitialize() };
            }
            let _ = tx.send(Event::ServiceReady(result));
        });
    }
    fn tick(&mut self) {
        if self
            .activate
            .is_some_and(|h| unsafe { WaitForSingleObject(h, 0) == WAIT_OBJECT_0 })
        {
            self.ensure_service();
            self.show();
            unsafe {
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
        let now = Instant::now();
        let mut redraw = self.panel.tick(now);
        redraw |= self.view.poll_tooltip();
        let mut progress = None;
        if !self.starting_service && self.updates.poll(self.hwnd, |v| progress = Some(v)) {
            self.exit(0);
            return;
        }
        if let Some(text) = progress {
            self.note(text);
            redraw = true;
        }
        if self.smoke.is_none()
            && let Some(studio) = self.view.studio.clone()
            && let Ok(mut control) = studio.try_borrow_mut()
        {
            let error = control.poll();
            redraw |= std::mem::take(&mut control.dirty);
            let keys = std::mem::take(&mut control.keys_changed);
            drop(control);
            if let Some(msg) = error {
                self.note(msg);
                redraw = true;
            }
            if keys
                && !self
                    .keys
                    .refresh(self.hwnd, &self.outputs, self.view.studio.as_ref())
            {
                self.note("部分热键已被占用");
            }
        }
        if let Some(launcher) = &mut self.view.launcher {
            redraw |= launcher.web.update(&launcher.paths, self.smoke.is_none());
        }
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::ServiceReady(result) => {
                    self.starting_service = false;
                    match result {
                        Ok(true) => {
                            // The previous pipe may be in a 30-second reconnect backoff.
                            if self.view.temp {
                                self.sensors = Some(service::monitor());
                            }
                            self.last_cache = now - Duration::from_secs(3);
                        }
                        Ok(false) => {}
                        Err(e) => self.note(format!("OneBoxSvc 启动失败 · {}", e.message())),
                    }
                }
                Event::Tray(command) => {
                    if let Err(e) = self.command(command) {
                        self.error(e);
                    }
                }
                Event::Dropped(items) => {
                    if let Some(launcher) = &mut self.view.launcher {
                        match launcher.add_dropped(items) {
                            Err(e) => self.error(e),
                            Ok(rejected) if rejected > 0 => {
                                self.note(format!("快捷启动已满，未添加 {rejected} 项"))
                            }
                            Ok(_) => {}
                        }
                        if !self.panel.expanded() {
                            self.panel.toggle();
                        }
                    }
                }
                Event::StudioOptions => {
                    if let Err(e) = self.command(Command::Settings(7)) {
                        self.error(e);
                    }
                }
                Event::Settings(action) => {
                    use crate::settings::Notification;
                    let result = match action {
                        Notification::Apply(keys) => self.apply_settings(&keys),
                        Notification::CheckUpdate => self.command(Command::CheckUpdate),
                        Notification::ClearHistory => {
                            clipboard::HistoryWorker::clear(self.clipboard.as_ref())
                        }
                    };
                    if let Err(e) = result {
                        self.error(e)
                    }
                }
                Event::Screenshot(result) => {
                    if let Some(old) = self.toast.take()
                        && unsafe { IsWindow(Some(old)).as_bool() }
                    {
                        crate::windows_ui::close(old);
                    }
                    match crate::toast::show(self.hwnd, result) {
                        Ok(hwnd) => self.toast = Some(hwnd),
                        Err(err) => self.error(err),
                    }
                }
                Event::Region(outcome) => {
                    self.selecting = false;
                    match outcome {
                        Ok(Some(png)) => {
                            if let Err(e) = self.start_translation(translate::Source::Image(png)) {
                                self.error(e)
                            }
                        }
                        Ok(None) => (),
                        Err(e) => self.error(e),
                    }
                }
                Event::Translated(result) => {
                    self.translating = false;
                    self.view.status = None;
                    if let Err(e) = translate::show(self.hwnd, result) {
                        self.error(e)
                    }
                }
                Event::Plans(plans) => {
                    self.view.plans = plans;
                    self.plans_pending = false;
                }
                Event::Power(success) => {
                    if !success {
                        self.note("电源计划切换失败");
                    }
                    self.refresh_slow();
                }
                Event::Cache(bytes) => {
                    self.cache_pending = false;
                    self.view.cache = bytes;
                }
                Event::Clean(result) => {
                    self.cleaning = false;
                    self.note(match result {
                        Ok(bytes) => format!("已释放 {:.0} MB", bytes as f64 / 1048576.),
                        Err(_) => "清理失败，请检查 OneBox 服务".into(),
                    });
                    self.refresh_readings();
                }
            }
            redraw = true;
        }
        if let Some(sensors) = &self.sensors {
            while let Ok(snapshot) = sensors.try_recv() {
                if let Some(values) = snapshot.as_ref().filter(|s| s.ready) {
                    self.history.record(values);
                }
                self.view.update(snapshot);
                redraw = true;
            }
        }
        if now.saturating_duration_since(self.last_refresh) >= Duration::from_secs(1) {
            if let Some(worker) = &self.clipboard {
                worker.poll();
            }
            let before = (self.view.volume, self.view.memory.map(|m| m.percent));
            self.refresh_readings();
            redraw |= self.panel.expanded()
                || before != (self.view.volume, self.view.memory.map(|m| m.percent));
        }
        if self.last_slow.elapsed().as_secs() >= 10 {
            self.refresh_slow();
            redraw = true;
        }
        if self.view.mem
            && self.smoke.is_none()
            && !self.cache_pending
            && self.visible
            && self.panel.expanded()
            && self.last_cache.elapsed().as_secs() >= 3
        {
            self.last_cache = now;
            self.cache_pending = true;
            let tx = self.sender.clone();
            thread::spawn(move || {
                let _ = tx.send(Event::Cache(service::cache().ok()));
            });
        }
        if self
            .view
            .status
            .as_ref()
            .is_some_and(|(t, _)| t.elapsed().as_secs() >= 4)
        {
            self.view.status = None;
            redraw = true;
        }
        if redraw {
            self.repaint();
        }
        if let Some(dir) = self.smoke.clone() {
            let warmup = if self.sensors.is_some() { 5000 } else { 0 };
            let elapsed = self.start.elapsed().as_millis().saturating_sub(warmup);
            if self.smoke_step == 0 && elapsed >= 1600 {
                self.snapshot(&dir.join("expanded.bmp"));
                if let Err(e) = self.preview(&dir) {
                    eprintln!("{e}");
                    self.exit(3);
                    return;
                }
                self.panel.toggle();
                self.repaint();
                self.smoke_step = 1;
            } else if self.smoke_step == 1 && elapsed >= 3200 {
                self.snapshot(&dir.join("collapsed.bmp"));
                self.panel.toggle();
                self.repaint();
                self.smoke_step = 2;
            } else if elapsed >= 5000 {
                self.exit(0);
            }
        }
    }

    fn preview(&mut self, dir: &std::path::Path) -> Result<()> {
        let old = (
            self.view.power_closed,
            self.view.audio_closed,
            self.view.metrics_closed,
        );
        self.view.power_closed = false;
        self.view.audio_closed = false;
        self.view.metrics_closed = false;
        let size = self.dimensions();
        let mut canvas = Canvas::new(size)?;
        if let Some(launcher) = &self.view.launcher {
            canvas.sync_icons(launcher);
        }
        canvas.begin(size, self.scale)?;
        self.view.draw(&canvas, &self.panel);
        canvas.finish_bmp(&dir.join("sections.bmp"))?;
        self.view.toggle_more();
        canvas.begin(self.dimensions(), self.scale)?;
        self.view.draw(&canvas, &self.panel);
        canvas.finish_bmp(&dir.join("metrics.bmp"))?;
        self.view.toggle_more();
        let saved = self
            .view
            .studio
            .replace(crate::studio::control::Controller::load());
        let closed = std::mem::replace(&mut self.view.studio_closed, false);
        let size = self.dimensions();
        canvas.begin(size, self.scale)?;
        self.view.draw(&canvas, &self.panel);
        canvas.finish_bmp(&dir.join("with-onemic.bmp"))?;
        self.view.studio = saved;
        self.view.studio_closed = closed;
        (
            self.view.power_closed,
            self.view.audio_closed,
            self.view.metrics_closed,
        ) = old;
        crate::chart::preview(&dir.join("chart.bmp"), self.history.data.clone())?;
        crate::toast::preview(dir)?;
        crate::text_window::preview(self.hwnd, dir)?;
        crate::settings::preview(dir, self.view.snapshot.clone())?;
        crate::desktop::menu::preview(dir)?;
        tray_menu::preview(dir)?;
        crate::studio::window::preview(dir)?;
        clipboard::preview(self.hwnd, dir)?;
        crate::translated_image::preview(dir)
    }
    fn snapshot(&self, path: &std::path::Path) {
        if self
            .canvas
            .as_ref()
            .is_none_or(|c| c.save_bmp(path).is_err())
        {
            self.exit(2);
        }
    }
    fn exit(&self, code: i32) {
        unsafe {
            PostQuitMessage(code);
        }
    }
    fn hide(&mut self) {
        if self.tray.is_none() {
            self.exit(0);
            return;
        }
        self.visible = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.canvas = None;
    }
    fn show(&mut self) {
        self.visible = true;
        self.repaint();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    /// Entries for the card under the pointer: its place, visibility and settings.
    fn card_items(
        &self,
        menu: &mut Popup<Command>,
        card: &'static str,
        source: Action,
    ) -> Result<()> {
        for (label, up) in [("上移", true), ("下移", false)] {
            if let Some(order) = self.view.moved(card, up) {
                let order = modules::format_order(&order);
                menu.item(label, false, Command::Arrange(order))?;
            }
        }
        // The shortcut row has no switch of its own, only its shortcuts do.
        let module = match source {
            _ if card != modules::TOOLS => Some(card),
            Action::Translate => Some("Translate"),
            Action::Clipboard => Some("Clipboard"),
            Action::Gallery => Some("Gallery"),
            _ => None,
        };
        if let Some(id) = module {
            menu.item("隐藏此板块", false, Command::HideModule(id))?;
        }
        menu.item("板块设置…", false, Command::Settings(MODULE_TAB))
    }
    fn menu(&mut self, source: Action, card: Option<&'static str>) -> Result<()> {
        let mut menu = Popup::new()?;
        match source {
            Action::Device(i) => {
                let Some(device) = self.view.devices.get(i) else {
                    return Ok(());
                };
                menu.item(
                    &device.name,
                    device.active,
                    Command::Device(device.id.clone()),
                )?;
                menu.separator()?;
                menu.item(
                    "设置快捷键…",
                    false,
                    Command::DeviceShortcut(device.name.clone()),
                )?;
                if device.hotkey.is_some_and(|k| k != 0) {
                    menu.item(
                        "清除快捷键",
                        false,
                        Command::ClearDeviceKey(device.name.clone()),
                    )?;
                }
                menu.item(
                    "隐藏设备",
                    false,
                    Command::HideDevice(device.name.clone(), true),
                )?;
                menu.item("显示已隐藏设备", false, Command::Hidden)?;
                menu.item("声音设置", false, Command::SoundOptions)?;
            }
            Action::Translate => {
                menu.item("框选图片翻译…", false, Command::Region)?;
                menu.item("输入文本翻译…", false, Command::Translate)?;
                menu.item(
                    "翻译剪贴板文本  Ctrl+Shift+T",
                    false,
                    Command::TranslateText,
                )?;
                menu.item("翻译剪贴板图片", false, Command::TranslateImage)?;
                menu.separator()?;
                menu.item("百度翻译设置…", false, Command::Settings(3))?;
            }
            Action::Power => {
                for plan in &self.view.plans {
                    menu.item(&plan.name, plan.active, Command::Plan(plan.id))?;
                }
                menu.separator()?;
                menu.item("系统电源选项", false, Command::PowerOptions)?;
            }
            Action::Output => {
                for device in &self.view.devices {
                    menu.item(
                        &device.name,
                        device.active,
                        Command::Device(device.id.clone()),
                    )?;
                }
                menu.separator()?;
                menu.item("声音设置", false, Command::SoundOptions)?;
                menu.item("刷新设备", false, Command::Refresh)?;
            }
            Action::Monitor | Action::MoreMetrics => {
                menu.item("监控设置…", false, Command::Settings(6))?;
            }
            Action::Clean => {
                let flags = machine::saved_flags();
                for (i, &(_, name, flag)) in machine::CLEAN_AREAS.iter().enumerate() {
                    menu.item(name, flags & flag != 0, Command::CleanOption(i))?;
                }
            }
            _ => {
                menu.header = true;
                if let Some(card) = card {
                    self.card_items(&mut menu, card, source)?;
                    menu.separator()?;
                }
                menu.item("显示窗口", false, Command::Show)?;
                menu.item("开机自启", prefs::starts(), Command::Startup)?;
                menu.item(
                    if self.panel.expanded() {
                        "折叠窗口"
                    } else {
                        "展开窗口"
                    },
                    false,
                    Command::Toggle,
                )?;
                menu.item("始终置顶", self.panel.topmost, Command::Top)?;
                menu.item("锁定位置", self.panel.locked, Command::Lock)?;
                menu.item("自动折叠", self.panel.auto, Command::Auto)?;
                menu.item(
                    "手动折叠后也自动展开",
                    self.panel.expand_manual,
                    Command::ExpandManual,
                )?;
                menu.separator()?;
                if self.view.studio.is_some() {
                    menu.item("OneMic", false, Command::Studio)?;
                }
                if self.clipboard.is_some() {
                    menu.item("剪贴板历史", false, Command::Clipboard(false))?;
                }
                if self.view.audio {
                    menu.item("显示已隐藏设备", false, Command::Hidden)?;
                }
                if prefs::module("Translate") {
                    menu.item("文本翻译…", false, Command::Translate)?;
                    menu.item("百度翻译设置…", false, Command::Settings(3))?;
                }
                if self.view.mem {
                    menu.item("清理内存", false, Command::Clean)?;
                    menu.item("选择清理项目…", false, Command::Options)?;
                }
                menu.item("主题…", false, Command::Themes)?;
                menu.item("设置…", false, Command::Settings(0))?;
                menu.item("检查更新…", false, Command::CheckUpdate)?;
                menu.item("刷新状态", false, Command::Refresh)?;
                menu.separator()?;
                menu.item("退出 OneBox", false, Command::Exit)?;
            }
        }
        if let Some(card) = card.filter(|_| !menu.header) {
            menu.separator()?;
            self.card_items(&mut menu, card, source)?;
        }
        if let Some(command) = menu.pick(self.hwnd) {
            self.command(command)?;
        }
        Ok(())
    }

    fn start_translation(&mut self, source: translate::Source) -> Result<()> {
        if self.translating {
            self.note("正在翻译，请稍候");
            return Ok(());
        }
        let Some(client) = translate::Client::load(self.hwnd)? else {
            return Ok(());
        };
        self.translating = true;
        self.note("正在翻译…");
        let tx = self.sender.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Translated(client.run(source)));
        });
        Ok(())
    }
    fn command(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Studio => {
                if let Some(studio) = &self.view.studio {
                    let sender = self.sender.clone();
                    crate::studio::window::open(self.hwnd, studio.clone(), move || {
                        let _ = sender.send(Event::StudioOptions);
                    })?;
                }
            }
            Command::Settings(tab) => crate::settings::open(self.hwnd, tab)?,
            Command::CheckUpdate => {
                self.updates.start(true);
                self.note("正在检查更新…");
            }
            Command::Startup => prefs::startup(!prefs::starts())?,
            Command::ClearDeviceKey(name) => {
                prefs::set_device(&name, "hotkey", 0)?;
                self.refresh_slow();
            }
            Command::DeviceShortcut(name) => {
                let current = prefs::device_key(&name).unwrap_or_default();
                if let Some(v) =
                    crate::input::shortcut(self.hwnd, current, crate::input::Shortcut::Device)?
                {
                    if keys::assigned_command(v)
                        || crate::studio::config::Config::load()
                            .sound_effects
                            .iter()
                            .any(|s| s.hotkey == v)
                    {
                        return Err(windows::core::Error::new(
                            E_INVALIDARG,
                            "该快捷键已被其他功能使用",
                        ));
                    }
                    prefs::set_device(&name, "hotkey", v)?;
                    for (other, key) in prefs::device_bindings() {
                        if other != name && key == v {
                            prefs::set_device(&other, "hotkey", 0)?;
                        }
                    }
                    self.refresh_slow();
                }
            }
            Command::Hidden => {
                if let Some(audio) = &mut self.audio {
                    let hidden: Vec<_> = audio
                        .all_devices()?
                        .into_iter()
                        .filter(|d| prefs::hidden(&d.name))
                        .collect();
                    if hidden.is_empty() {
                        self.note("没有已隐藏的设备");
                    } else {
                        let mut menu = Popup::new()?;
                        for d in hidden {
                            menu.item(&d.name, false, Command::HideDevice(d.name.clone(), false))?;
                        }
                        if let Some(c) = menu.pick(self.hwnd) {
                            self.command(c)?
                        }
                    }
                }
            }
            Command::HideDevice(name, hidden) => {
                prefs::set_device(&name, "hidden", hidden as u32)?;
                self.refresh_slow();
            }
            Command::Region => {
                if self.selecting || self.translating {
                    return Ok(());
                }
                let tx = self.sender.clone();
                crate::capture::select(move |rect| {
                    let image = rect.map(|r| crate::capture::grab(r)?.png()).transpose();
                    let _ = tx.send(Event::Region(image));
                })?;
                self.selecting = true;
            }
            Command::Clipboard(at_cursor) => {
                if let Some(worker) = &self.clipboard {
                    worker.show(self.hwnd, at_cursor)?
                } else {
                    self.note("剪贴板历史不可用")
                }
            }
            Command::Translate => crate::text_window::open(self.hwnd, None)?,
            Command::TranslateText => match clipboard::read_text() {
                Ok(text) if !text.trim().is_empty() => {
                    crate::text_window::open(self.hwnd, Some(text))?
                }
                _ => self.note("剪贴板中没有文本"),
            },
            Command::TranslateImage => match clipboard::read_image() {
                Ok(data) => self.start_translation(translate::Source::Image(data))?,
                _ => self.note("剪贴板中没有图片"),
            },
            Command::Show => self.show(),
            Command::Exit if self.updates.applying => self.note("正在应用更新，请稍候"),
            Command::Exit => self.exit(0),
            Command::Toggle => self.panel.toggle(),
            Command::Lock => {
                self.panel.locked = !self.panel.locked;
                prefs::set("LockPosition", self.panel.locked as u8)?;
            }
            Command::Top => {
                self.panel.topmost = !self.panel.topmost;
                self.topmost()?;
                prefs::set("Topmost", self.panel.topmost as u8)?;
            }
            Command::Auto => {
                self.panel.auto = !self.panel.auto;
                prefs::set("AutoCollapse", self.panel.auto as u8)?;
            }
            Command::ExpandManual => {
                self.panel.expand_manual = !self.panel.expand_manual;
                prefs::set("AutoExpandAfterManual", self.panel.expand_manual as u8)?;
            }
            Command::Clean => self.clean(false),
            Command::Options => self.menu(Action::Clean, None)?,
            Command::CleanOption(i) => {
                let (key, _, flag) = machine::CLEAN_AREAS[i];
                let enable = !prefs::enabled(key, flag & machine::DISRUPTIVE == 0);
                if crate::settings::confirm_clean_option(self.hwnd, key, enable) {
                    prefs::set(key, enable as u8)?;
                }
            }
            Command::PowerOptions => open("powercfg.cpl")?,
            Command::SoundOptions => open("ms-settings:sound")?,
            Command::Plan(id) => {
                let tx = self.sender.clone();
                thread::spawn(move || {
                    let _ = tx.send(Event::Power(machine::activate(&id).is_ok()));
                });
            }
            Command::Device(id) => {
                audio::activate(&id)?;
                self.refresh_slow();
                self.refresh_readings();
            }
            Command::Refresh => {
                self.refresh_slow();
                self.refresh_readings();
            }
            Command::Themes => {
                let mut menu = Popup::new()?;
                let current = theme_choice();
                for (i, (value, name, detail)) in theme::CHOICES.into_iter().enumerate() {
                    menu.item(
                        &format!("{name} · {detail}"),
                        i == current,
                        Command::Theme(value),
                    )?;
                }
                if let Some(choice) = menu.pick(self.hwnd) {
                    self.command(choice)?;
                }
            }
            Command::Theme(value) => {
                prefs::set(theme::PREF, value)?;
                theme::reload();
                crate::windows_ui::redraw_all();
            }
            Command::Arrange(order) => {
                prefs::set(modules::ORDER_PREF, order)?;
                self.apply_settings(&[modules::ORDER_PREF.into()])?;
            }
            Command::HideModule(id) => {
                let key = modules::pref(id);
                prefs::set(&key, 0)?;
                self.apply_settings(&[key])?;
                let name = modules::find(id).map_or(id, |m| m.name);
                self.note(format!("已隐藏「{name}」，可在板块设置中恢复"));
            }
        }
        Ok(())
    }
    fn hotkey(&mut self, id: i32) -> Result<()> {
        match id {
            STUDIO_SWITCH..=0xbf84 if let Some(studio) = &self.view.studio => {
                studio
                    .borrow_mut()
                    .toggle(crate::studio::control::SWITCHES[(id - STUDIO_SWITCH) as usize].1)?;
            }
            STUDIO_STOP if let Some(studio) = &self.view.studio => studio.borrow_mut().stop_sound(),
            STUDIO_SOUND..=0xbfcf if let Some(studio) = &self.view.studio => {
                studio.borrow_mut().play((id - STUDIO_SOUND) as usize)?
            }
            SCREENSHOT if !self.shooting.swap(true, Ordering::AcqRel) => {
                let sender = self.sender.clone();
                let active = self.shooting.clone();
                thread::spawn(move || {
                    let result = screenshot::take();
                    active.store(false, Ordering::Release);
                    let _ = sender.send(Event::Screenshot(result));
                });
            }
            IMAGE_TRANSLATE if prefs::module("Translate") => self.command(Command::Region)?,
            TRANSLATE if prefs::module("Translate") => self.command(Command::TranslateText)?,
            CLIPBOARD => self.command(Command::Clipboard(true))?,
            AUDIO_CYCLE if !self.view.devices.is_empty() => {
                let list = &self.view.devices;
                let i = list
                    .iter()
                    .position(|d| d.active)
                    .map_or(0, |i| (i + 1) % list.len());
                self.command(Command::Device(list[i].id.clone()))?;
            }
            POWER_CYCLE if !self.view.plans.is_empty() => {
                let list = &self.view.plans;
                let i = list
                    .iter()
                    .position(|d| d.active)
                    .map_or(0, |i| (i + 1) % list.len());
                self.command(Command::Plan(list[i].id))?;
            }
            n if (FIRST_DEVICE..FIRST_DEVICE + 256).contains(&n) => {
                if let Some(dev) = self.outputs.get((n - FIRST_DEVICE) as usize) {
                    self.command(Command::Device(dev.id.clone()))?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn volume(&mut self, level: u32) -> Result<()> {
        if let Some(a) = &self.audio {
            a.set_volume(level)?;
            self.view.volume = a.volume();
        }
        Ok(())
    }
    fn click(&mut self, action: Action, x: f32) -> Result<()> {
        match action {
            Action::OneMic => {
                self.view.studio_closed = !self.view.studio_closed;
                prefs::set("UI.OneMicCollapsed", self.view.studio_closed as u8)?;
            }
            Action::Studio(button) => match button {
                crate::studio::control::Button::Open => self.command(Command::Studio)?,
                crate::studio::control::Button::Settings => self.command(Command::Settings(7))?,
                _ => {
                    if let Some(studio) = &self.view.studio {
                        studio.borrow_mut().toggle(button)?;
                    }
                }
            },
            Action::Trend => crate::chart::show(self.hwnd, self.history.data.clone())?,
            Action::Gallery => crate::capture::gallery()?,
            Action::Power => {
                self.view.power_closed = !self.view.power_closed;
                prefs::set("UI.PowerCollapsed", self.view.power_closed as u8)?;
            }
            Action::Output => {
                self.view.audio_closed = !self.view.audio_closed;
                prefs::set("UI.AudioCollapsed", self.view.audio_closed as u8)?;
            }
            Action::MoreMetrics => self.view.toggle_more(),
            Action::Monitor => {
                self.view.metrics_closed = !self.view.metrics_closed;
                prefs::set("UI.MetricsCollapsed", self.view.metrics_closed as u8)?;
            }
            Action::Plan(i) => {
                if let Some(p) = self.view.plans.get(i) {
                    self.command(Command::Plan(p.id))?
                }
            }
            Action::Device(i) => {
                if let Some(d) = self.view.devices.get(i) {
                    self.command(Command::Device(d.id.clone()))?
                }
            }
            Action::Translate => self.command(Command::Translate)?,
            Action::Clipboard => self.command(Command::Clipboard(false))?,
            Action::Slot(i) => {
                if let Some(launcher) = &mut self.view.launcher {
                    if let Some(path) = launcher.paths.get(i) {
                        open(path)?;
                    } else {
                        launcher.menu(self.hwnd, i)?;
                    }
                }
            }
            Action::Fold => self.panel.toggle(),
            Action::Lock => self.command(Command::Lock)?,
            Action::Hide => self.hide(),
            Action::Clean => self.clean(false),
            Action::Mute => {
                if let Some(a) = &self.audio {
                    a.toggle_mute()?;
                    self.view.volume = a.volume();
                }
            }
            Action::Volume => {
                self.drag = Some(Drag::Volume);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.volume(view::volume_at(x))?;
            }
            _ => self.menu(action, None)?,
        }
        Ok(())
    }
    fn cursor(&self) -> POINT {
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        p
    }
    fn motion(&mut self, x: f32, y: f32) -> Result<()> {
        if !self.inside {
            self.inside = true;
            let mut event = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                hwndTrack: self.hwnd,
                dwFlags: TME_LEAVE,
                ..Default::default()
            };
            unsafe {
                TrackMouseEvent(&mut event)?;
            }
            self.panel.enter();
            self.repaint();
        }
        match self.drag {
            Some(Drag::Window(dx, dy)) => {
                let p = self.cursor();
                unsafe {
                    SetWindowPos(
                        self.hwnd,
                        None,
                        p.x - dx,
                        p.y - dy,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    )?;
                }
            }
            Some(Drag::Volume) => {
                self.volume(view::volume_at(x))?;
                self.repaint();
            }
            None => {
                let hover = view::hit(&self.hits, x, y);
                if hover != self.view.hover {
                    self.view.set_hover(hover);
                    self.repaint();
                }
            }
        }
        Ok(())
    }

    pub fn dispatch(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Result<Option<LRESULT>> {
        let x = lp.0 as i16 as f32 / self.scale;
        let y = (lp.0 >> 16) as i16 as f32 / self.scale;
        if self.smoke.is_some() && msg != WM_TIMER && msg != WM_CLOSE {
            return Ok(None);
        }
        if matches!(
            msg,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_CLOSE
        ) {
            self.view.tooltip = false;
            self.view.hover_started = None;
        }
        match msg {
            WM_TIMER if wp.0 == 1 => {
                self.tick();
                return Ok(Some(LRESULT(0)));
            }
            WM_TIMER if wp.0 == 2 => {
                self.auto_clean();
            }
            WM_CLOSE => self.hide(),
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                self.position(false)?;
            }
            // Windows broadcasts this when the light or dark app mode changes.
            WM_SETTINGCHANGE => {
                if theme::reload() {
                    crate::windows_ui::redraw_all();
                    self.position(false)?;
                }
                return Ok(None);
            }
            WM_MOUSEMOVE => {
                self.motion(x, y)?;
                return Ok(Some(LRESULT(0)));
            }
            WM_MOUSELEAVE => {
                self.inside = false;
                self.view.set_hover(None);
                if self.drag.is_none() {
                    self.panel.leave(Instant::now());
                }
            }
            WM_LBUTTONDOWN => {
                if let Some(action) = view::hit(&self.hits, x, y) {
                    self.click(action, x)?;
                } else if y < panel::HEADER && !self.panel.locked {
                    let r = bounds(self.hwnd);
                    let p = self.cursor();
                    self.drag = Some(Drag::Window(p.x - r.left, p.y - r.top));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                if matches!(self.drag, Some(Drag::Window(..))) {
                    self.save_position();
                }
                if self.drag.take().is_some() && msg == WM_LBUTTONUP {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                if !self.inside {
                    self.panel.leave(Instant::now());
                }
            }
            WM_RBUTTONUP => {
                let card = self.view.card_at(&self.panel, x, y);
                match view::hit(&self.hits, x, y) {
                    Some(Action::Slot(i)) => {
                        if let Some(launcher) = &mut self.view.launcher {
                            launcher.menu(self.hwnd, i)?;
                        }
                    }
                    Some(Action::Plan(_)) => self.menu(Action::Power, card)?,
                    Some(action) => self.menu(action, card)?,
                    None => self.menu(Action::Settings, card)?,
                }
            }
            WM_DROPFILES => {
                if let Some(launcher) = &mut self.view.launcher {
                    let rejected = launcher.drop_files(wp)?;
                    if rejected > 0 {
                        self.note(format!("快捷启动已满，未添加 {rejected} 项"));
                    }
                    if !self.panel.expanded() {
                        self.panel.toggle();
                    }
                }
            }
            WM_MOUSEWHEEL if self.view.audio => {
                if let Some((level, _)) = self.view.volume {
                    self.volume(
                        (level as i32 + if (wp.0 >> 16) as i16 > 0 { 2 } else { -2 }).clamp(0, 100)
                            as u32,
                    )?;
                }
            }
            WM_SETCURSOR if self.view.hover.is_some() => {
                unsafe {
                    SetCursor(Some(LoadCursorW(None, IDC_HAND)?));
                }
                return Ok(Some(LRESULT(1)));
            }
            WM_HOTKEY if self.keys.registered(wp.0 as i32, lp) => self.hotkey(wp.0 as i32)?,
            SHOW_MESSAGE => {
                self.ensure_service();
                self.show();
            }
            TRAY_MESSAGE => match lp.0 as u32 {
                WM_LBUTTONUP => self.show(),
                WM_MBUTTONUP if self.view.mem => self.clean(false),
                WM_RBUTTONUP => tray_menu::open(self)?,
                _ => return Ok(Some(LRESULT(0))),
            },
            _ if self
                .tray
                .as_ref()
                .is_some_and(|t| t.taskbar_created == msg && msg != 0) =>
            {
                if let Some(t) = &self.tray {
                    t.add()?;
                }
            }
            _ => return Ok(None),
        }
        self.repaint();
        Ok(Some(LRESULT(0)))
    }
    pub fn error(&mut self, err: windows::core::Error) {
        self.note(format!("操作失败 · {}", err.message()));
        self.repaint();
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.keys.clear(self.hwnd);
        unsafe {
            if let Some(h) = self.activate.take() {
                let _ = CloseHandle(h);
            }
            let _ = KillTimer(Some(self.hwnd), 1);
            let _ = KillTimer(Some(self.hwnd), 2);
        }
    }
}

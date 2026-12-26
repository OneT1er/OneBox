use super::{
    config::Config,
    engine::{Change, Engine, Meters, Notice},
    sound::Clip,
    wasapi,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows::{
    Win32::Foundation::{E_FAIL, HWND},
    core::{Error, Result},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Open,
    Share,
    Music,
    Monitor,
    Noise,
    Eq,
    Explode,
    Settings,
}
pub const BUTTONS: [Button; 8] = [
    Button::Open,
    Button::Share,
    Button::Music,
    Button::Monitor,
    Button::Noise,
    Button::Eq,
    Button::Explode,
    Button::Settings,
];
pub const SWITCHES: [(&str, Button); 5] = [
    ("Denoise", Button::Noise),
    ("Eq", Button::Eq),
    ("Music", Button::Music),
    ("Explode", Button::Explode),
    ("Monitor", Button::Monitor),
];
pub type Shared = Rc<RefCell<Controller>>;
pub fn error(e: impl ToString) -> Error {
    Error::new(E_FAIL, e.to_string())
}
pub struct Controller {
    pub config: Config,
    pub wanted: bool,
    pub running: bool,
    pub status: String,
    pub meters: Meters,
    pub window: Option<HWND>,
    pub equalizer: Option<HWND>,
    pub dirty: bool,
    pub keys_changed: bool,
    worker: Option<Engine>,
    pending: Option<Receiver<std::result::Result<Clip, String>>>,
    retry: Option<Instant>,
}
impl Controller {
    pub fn load() -> Shared {
        Rc::new(RefCell::new(Self {
            config: Config::load(),
            wanted: false,
            running: false,
            status: String::new(),
            meters: Default::default(),
            window: None,
            equalizer: None,
            dirty: false,
            keys_changed: false,
            worker: None,
            pending: None,
            retry: None,
        }))
    }
    pub fn initialize(&mut self) {
        if self.config.auto_start_audio && !self.wanted {
            self.start();
        }
    }
    pub fn state(&self, button: Button) -> (&'static str, bool) {
        let s = &self.config;
        match button {
            Button::Open => ("OneMic", false),
            Button::Share => (
                if self.wanted {
                    "ShareStop"
                } else {
                    "ShareStart"
                },
                self.wanted,
            ),
            Button::Music => ("Music", s.music),
            Button::Monitor => ("Monitor", s.monitor),
            Button::Noise => ("Noise", s.denoise),
            Button::Eq => ("Equalizer", s.eq),
            Button::Explode => ("Explode", s.explode),
            Button::Settings => ("Settings", false),
        }
    }
    pub fn edit(&mut self, change: impl FnOnce(&mut Config)) -> Result<()> {
        let mut s = self.config.clone();
        change(&mut s);
        s.normalize();
        s.save().map_err(error)?;
        self.keys_changed |= !s.sound_effects.iter().map(|x| x.hotkey).eq(self
            .config
            .sound_effects
            .iter()
            .map(|x| x.hotkey));
        if let Some(worker) = &self.worker {
            let _ = worker.tx.send(Change::Settings(Box::new(s.clone())));
        }
        self.config = s;
        self.dirty = true;
        if self.wanted && self.worker.is_none() {
            self.start();
        }
        Ok(())
    }
    pub fn toggle(&mut self, button: Button) -> Result<()> {
        if button == Button::Share {
            if self.wanted {
                self.stop();
            } else {
                self.start();
            }
            return Ok(());
        }
        self.edit(|s| match button {
            Button::Noise => {
                s.denoise = !s.denoise;
                if s.denoise && s.model == "Off" {
                    s.model = "Balanced".into();
                }
            }
            Button::Eq => s.eq = !s.eq,
            Button::Monitor => s.monitor = !s.monitor,
            Button::Music => s.music = !s.music,
            Button::Explode => s.explode = !s.explode,
            _ => {}
        })
    }
    fn start(&mut self) {
        self.wanted = true;
        self.dirty = true;
        self.status = "正在连接音频设备…".into();
        self.retry = None;
        match Engine::start(self.config.clone()) {
            Ok(e) => self.worker = Some(e),
            Err(e) => self.failed(e.to_string()),
        }
    }
    pub fn stop(&mut self) {
        self.worker = None;
        self.pending = None;
        self.retry = None;
        self.wanted = false;
        self.running = false;
        self.dirty = true;
        self.meters = Default::default();
        self.status = "已停止 · 通话请切回实体麦克风".into();
    }
    fn failed(&mut self, message: String) {
        self.status = message;
        self.retry = Some(Instant::now() + Duration::from_secs(5));
        self.worker = None;
        self.running = false;
        self.dirty = true;
        self.meters = Default::default();
    }
    pub fn play(&mut self, index: usize) -> Result<()> {
        let Some(effect) = self.config.sound_effects.get(index).cloned() else {
            return Ok(());
        };
        if !self.wanted {
            self.start();
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::Builder::new()
            .name("OneMic soundpad".into())
            .spawn(move || {
                let _ = tx.send(wasapi::mta(|| Clip::decode(effect)).map_err(|e| e.to_string()));
            })
            .map_err(error)?;
        Ok(())
    }
    pub fn stop_sound(&mut self) {
        self.pending = None;
        if let Some(worker) = &self.worker {
            let _ = worker.tx.send(Change::StopSound);
        }
    }
    pub fn poll(&mut self) -> Option<String> {
        if self.wanted && self.retry.is_some_and(|t| Instant::now() >= t) {
            self.start();
        }
        let mut notice = None;
        if let Some(worker) = &self.worker {
            while let Ok(levels) = worker.levels.try_recv() {
                self.meters = levels;
            }
            for event in worker.messages.try_iter() {
                match event {
                    Notice::Running(status) => {
                        self.status = status;
                        self.running = true;
                        self.dirty = true;
                    }
                    Notice::Fault(message) => notice = Some(message),
                }
            }
        }
        if let Some(message) = &notice {
            self.failed(message.clone());
            self.pending = None;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(clip)) => {
                    self.pending = None;
                    if let Some(worker) = &self.worker {
                        let _ = worker.tx.send(Change::Play(clip));
                    }
                }
                Ok(Err(e)) => {
                    self.pending = None;
                    notice = Some(e.clone());
                    self.status = e;
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                _ => {}
            }
        }
        notice
    }
}

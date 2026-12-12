use super::{
    FRAME, Result, Stereo, config::Config, dsp::Dsp, noise::Noise, sound::Clip, wasapi::*,
};
use std::{
    sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::Media::Audio::{eCapture, eRender};

pub enum Change {
    Settings(Box<Config>),
    Play(Clip),
    StopSound,
    Stop,
}
#[derive(Default, Clone)]
pub struct Meters {
    pub input: f32,
    pub output: f32,
    pub music: f32,
    pub spectrum: [f32; 32],
    pub slow: bool,
    pub playing: Option<String>,
}
pub enum Notice {
    Running(String),
    Fault(String),
}
pub struct Engine {
    pub tx: Sender<Change>,
    pub messages: Receiver<Notice>,
    pub levels: Receiver<Meters>,
}
impl Engine {
    pub fn start(settings: Config) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (notify, messages) = mpsc::channel();
        let (meters, levels) = mpsc::sync_channel(2);
        thread::Builder::new()
            .name("OneMic".into())
            .spawn(move || {
                let mut task = Task {
                    settings,
                    rx,
                    notify,
                    meters,
                    clip: None,
                };
                if let Err(e) = mta(|| task.run()) {
                    let _ = task.notify.send(Notice::Fault(e.to_string()));
                }
            })?;
        Ok(Self {
            tx,
            messages,
            levels,
        })
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(Change::Stop);
    }
}

struct Task {
    settings: Config,
    rx: Receiver<Change>,
    notify: Sender<Notice>,
    meters: SyncSender<Meters>,
    clip: Option<Clip>,
}
struct Route {
    output: Render,
    monitor: Option<Render>,
    mic: Option<Capture>,
    music: Option<Capture>,
    pid: Option<u32>,
    dsp: Dsp,
    notes: Vec<String>,
}
fn mic_candidate<'a>(s: &Config, inputs: &'a [Endpoint]) -> Option<&'a Endpoint> {
    inputs
        .iter()
        .find(|d| !d.cable() && (s.input_id.is_empty() || s.input_id == d.id))
}
fn monitor_candidate<'a>(s: &Config, outputs: &'a [Endpoint]) -> Option<&'a Endpoint> {
    let mut local = outputs.iter().filter(|d| !d.cable());
    local
        .clone()
        .find(|d| d.id == s.monitor_id)
        .or_else(|| local.next())
}
// Poll device and process lists off the render thread. An unavailable input
// must not cause periodic breaks in the virtual cable's existing mix.
fn route_changed(s: &Config, pid: Option<u32>, need_mic: bool, need_monitor: bool) -> bool {
    (need_mic && devices(eCapture).is_ok_and(|v| mic_candidate(s, &v).is_some()))
        || (need_monitor && devices(eRender).is_ok_and(|v| monitor_candidate(s, &v).is_some()))
        || (s.music && applications().is_ok_and(|apps| resolve(s, &apps) != pid))
}
impl Route {
    fn connect(s: &Config) -> Result<Self> {
        let devices_out = devices(eRender)?;
        let dest = devices_out
            .iter()
            .find(|d| d.output() && (s.output_id.is_empty() || s.output_id == d.id))
            .ok_or("未找到 VB-CABLE 的 CABLE Input，请在 OneMic 选择虚拟输出")?;
        let output = Render::new(&dest.id, 40)?;
        let mut notes = Vec::new();
        let mic = if s.microphone {
            let inputs = devices(eCapture).unwrap_or_default();
            let mic = mic_candidate(s, &inputs).and_then(|d| Capture::microphone(&d.id).ok());
            if mic.is_none() {
                notes.push("麦克风不可用，等待重新连接".into());
            }
            mic
        } else {
            None
        };
        let dsp = Dsp::new(Noise::new(
            if mic.is_some() { s.mode() } else { "Off" },
            &std::env::current_exe()?,
        )?);
        let pid = if s.music {
            resolve(s, &applications()?)
        } else {
            None
        };
        let music = pid.map(Capture::music).transpose()?;
        if s.music && music.is_none() {
            notes.push("等待所选应用播放".into());
        }
        let monitor = if s.monitor || !s.sound_effects.is_empty() {
            let render =
                monitor_candidate(s, &devices_out).and_then(|d| Render::new(&d.id, 60).ok());
            if render.is_none() {
                notes.push("未找到可用的本地耳机".into());
            }
            render
        } else {
            None
        };
        Ok(Self {
            output,
            monitor,
            mic,
            music,
            pid,
            dsp,
            notes,
        })
    }
    fn status(&self) -> Notice {
        Notice::Running(if self.notes.is_empty() {
            "正在共享 · 关闭窗口后继续运行".into()
        } else {
            self.notes.join(" · ")
        })
    }
}
fn restart(a: &Config, b: &Config) -> bool {
    a.input_id != b.input_id
        || a.output_id != b.output_id
        || a.monitor_id != b.monitor_id
        || a.microphone != b.microphone
        || a.mode() != b.mode()
        || a.music != b.music
        || a.monitor != b.monitor
        || a.application_path != b.application_path
        || a.application_pid != b.application_pid
        || a.sound_effects.is_empty() != b.sound_effects.is_empty()
}
fn peak(data: &[f32]) -> f32 {
    data.iter().fold(0f32, |p, x| p.max(x.abs()))
}
struct Spectrum {
    fft: std::sync::Arc<dyn rustfft::Fft<f32>>,
    scratch: Vec<rustfft::num_complex::Complex32>,
    window: [f32; FRAME],
}
impl Spectrum {
    fn new() -> Self {
        let fft = rustfft::FftPlanner::new().plan_fft_forward(512);
        let scratch =
            vec![rustfft::num_complex::Complex32::default(); fft.get_inplace_scratch_len()];
        Self {
            fft,
            scratch,
            window: std::array::from_fn(|i| (std::f32::consts::PI * i as f32 / 479.).sin().powi(2)),
        }
    }
    fn measure(&mut self, samples: &Stereo) -> [f32; 32] {
        let mut data = [rustfft::num_complex::Complex32::default(); 512];
        for (i, &[l, r]) in samples.as_chunks::<2>().0.iter().enumerate() {
            let window = self.window[i];
            data[i].re = (l + r) * 0.5 * window;
        }
        self.fft.process_with_scratch(&mut data, &mut self.scratch);
        std::array::from_fn(|i| {
            let start = 1 + (i * i / 4);
            let end = (1 + (i + 1) * (i + 1) / 4).max(start + 1);
            let amp = data[start..end]
                .iter()
                .map(|x| x.norm())
                .fold(0f32, f32::max);
            (amp / 120.).sqrt().min(1.)
        })
    }
}
impl Task {
    fn run(&mut self) -> Result<()> {
        let mut spectrum = Spectrum::new();
        'connect: loop {
            let mut route = Route::connect(&self.settings)?;
            let _ = self.notify.send(route.status());
            let mut measured = Instant::now();
            let mut last_poll = Instant::now();
            let mut peaks = [0f32; 3];
            let mut slow = 0;
            let mut poll = None::<Receiver<bool>>;
            loop {
                loop {
                    match self.rx.try_recv() {
                        Ok(Change::Settings(next)) => {
                            let reconnect = restart(&self.settings, &next);
                            self.settings = *next;
                            if reconnect {
                                continue 'connect;
                            }
                        }
                        Ok(Change::Play(clip)) => self.clip = Some(clip),
                        Ok(Change::StopSound) => self.clip = None,
                        Ok(Change::Stop) | Err(TryRecvError::Disconnected) => return Ok(()),
                        Err(TryRecvError::Empty) => break,
                    }
                }
                let s = &self.settings;
                if last_poll.elapsed() >= Duration::from_secs(4) && self.clip.is_none() {
                    last_poll = Instant::now();
                    let need_mic = s.microphone && route.mic.is_none();
                    let need_monitor =
                        (s.monitor || !s.sound_effects.is_empty()) && route.monitor.is_none();
                    if (need_mic || need_monitor || s.music) && poll.is_none() {
                        let pid = route.pid;
                        let (tx, rx) = mpsc::channel();
                        let config = s.clone();
                        thread::spawn(move || {
                            let _ = mta(|| {
                                let _ =
                                    tx.send(route_changed(&config, pid, need_mic, need_monitor));
                                Ok(())
                            });
                        });
                        poll = Some(rx);
                    }
                }
                if let Some(rx) = &poll
                    && self.clip.is_none()
                {
                    match rx.try_recv() {
                        Ok(true) => continue 'connect,
                        Ok(_) | Err(TryRecvError::Disconnected) => poll = None,
                        _ => {}
                    }
                }
                if !route.output.ready()? {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                }
                let mut stereo = [0f32; FRAME * 2];
                let mut music = stereo;
                let mut sound = stereo;
                let mut out = stereo;
                let mut monitor = stereo;
                if let Some(input) = &mut route.mic
                    && input.read(&mut stereo).is_err()
                {
                    route.mic = None;
                    route.dsp.noise = Noise::Off;
                    route.notes.push("麦克风断开，等待重新连接".into());
                    let _ = self.notify.send(route.status());
                }
                if let Some(input) = &mut route.music
                    && input.read(&mut music).is_err()
                {
                    route.music = None;
                    route.pid = None;
                    route.notes.push("等待所选应用播放".into());
                    let _ = self.notify.send(route.status());
                }
                let active = self.clip.is_some();
                if let Some(clip) = &mut self.clip
                    && !clip.next(s, &mut sound)
                {
                    self.clip = None;
                }
                let mic = std::array::from_fn(|i| (stereo[2 * i] + stereo[2 * i + 1]) * 0.5);
                peaks[0] = peaks[0].max(peak(&mic));
                peaks[1] = peaks[1].max(peak(&music));
                let clock = Instant::now();
                route
                    .dsp
                    .process(s, mic, &music, &sound, &mut out, &mut monitor)?;
                if clock.elapsed().as_millis() >= 10 {
                    slow += 1;
                } else {
                    slow = 0;
                }
                route.output.write(&out)?;
                if (s.monitor || active)
                    && let Some(local) = &route.monitor
                    && local
                        .ready()
                        .and_then(|r| if r { local.write(&monitor) } else { Ok(()) })
                        .is_err()
                {
                    route.monitor = None;
                    route.notes.push("本地监听断开".into());
                    let _ = self.notify.send(route.status());
                }
                peaks[2] = peaks[2].max(peak(&out));
                if measured.elapsed() >= Duration::from_millis(80) {
                    let _ = self.meters.try_send(Meters {
                        input: peaks[0],
                        music: peaks[1],
                        output: peaks[2],
                        spectrum: spectrum.measure(&out),
                        slow: slow >= 10,
                        playing: self.clip.as_ref().map(|c| c.id.clone()),
                    });
                    peaks.fill(0.);
                    measured = Instant::now();
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_endpoints_exclude_virtual_cables_and_respect_the_selected_mic() {
        let s = Config {
            input_id: "mic".into(),
            monitor_id: "ear".into(),
            ..Default::default()
        };
        let mut devices = vec![Endpoint {
            id: "cable".into(),
            name: "CABLE Input (VB-Audio Virtual Cable)".into(),
            default: true,
        }];
        assert!(monitor_candidate(&s, &devices).is_none());
        assert!(mic_candidate(&s, &devices).is_none());
        devices.push(Endpoint {
            id: "ear".into(),
            name: "Headphones".into(),
            default: false,
        });
        assert_eq!(monitor_candidate(&s, &devices).unwrap().id, "ear");
        assert!(mic_candidate(&s, &devices).is_none());
        devices.push(Endpoint {
            id: "mic".into(),
            name: "Microphone".into(),
            default: true,
        });
        assert_eq!(mic_candidate(&s, &devices).unwrap().id, "mic");
    }
    #[test]
    fn changing_live_levels_does_not_reopen_devices() {
        let a = Config::default();
        let mut b = a.clone();
        b.mic_gain = 1.5;
        b.eq = true;
        b.bands[2] = 3.;
        assert!(!restart(&a, &b));
        b.model = "Eco".into();
        assert!(restart(&a, &b));
    }
    #[test]
    fn spectrum_silent_or_peaked() {
        assert_eq!(Spectrum::new().measure(&[0.; 960]), [0.; 32]);
        let wave = std::array::from_fn(|i| ((i / 2) as f32 * std::f32::consts::TAU / 48.).sin());
        assert!(peak(&Spectrum::new().measure(&wave)) > 0.8);
    }
}

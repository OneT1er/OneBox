use super::{FRAME, Mono, Result, gtcrn::Gtcrn};
use libloading::Library;
use std::{
    ffi::c_void,
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::Duration,
};

type Process = unsafe extern "C" fn(*mut c_void, *mut f32, *const f32) -> f32;
type Destroy = unsafe extern "C" fn(*mut c_void);
pub struct RnNoise {
    _library: Library,
    state: *mut c_void,
    run: Process,
    destroy: Destroy,
    previous: Mono,
}
impl RnNoise {
    fn new(root: &Path) -> Result<Self> {
        // The pinned DLL exports the standard Xiph RNNoise C API. The state
        // belongs to this single audio thread and is destroyed before unloading.
        unsafe {
            let lib = Library::new(root.join("Native/rnnoise.dll"))?;
            let size = *lib.get::<unsafe extern "C" fn() -> i32>(b"rnnoise_get_frame_size")?;
            if size() != FRAME as i32 {
                return Err("RNNoise 帧长不匹配".into());
            }
            let create =
                *lib.get::<unsafe extern "C" fn(*mut c_void) -> *mut c_void>(b"rnnoise_create")?;
            let run = *lib.get::<Process>(b"rnnoise_process_frame")?;
            let destroy = *lib.get::<Destroy>(b"rnnoise_destroy")?;
            let state = create(std::ptr::null_mut());
            if state.is_null() {
                return Err("RNNoise 初始化失败".into());
            }
            Ok(Self {
                _library: lib,
                state,
                run,
                destroy,
                previous: [0.; FRAME],
            })
        }
    }
    fn process(&mut self, frame: &mut Mono, strength: f32) {
        let dry = *frame;
        let pcm = dry.map(|s| s * 32768.);
        unsafe {
            (self.run)(self.state, frame.as_mut_ptr(), pcm.as_ptr());
        }
        for (wet, last) in frame.iter_mut().zip(&self.previous) {
            *wet = *wet / 32768. * strength + last * (1. - strength);
        }
        self.previous = dry;
    }
}
impl Drop for RnNoise {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.state) }
    }
}

pub struct DeepFilter {
    child: Child,
    input: ChildStdin,
    output: Receiver<Mono>,
}
impl DeepFilter {
    fn new(exe: &Path) -> Result<Self> {
        let mut child = Command::new(exe)
            .arg("--audio-denoise-worker")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().ok_or("未建立降噪输入管道")?;
        let mut reader = child.stdout.take().ok_or("未建立降噪输出管道")?;
        let (tx, output) = mpsc::sync_channel(1);
        let worker = Self {
            child,
            input,
            output,
        };
        std::thread::Builder::new()
            .name("DeepFilterNet3".into())
            .spawn(move || {
                let mut header = [0; 4];
                if reader.read_exact(&mut header).is_err()
                    || u32::from_le_bytes(header) != FRAME as u32
                {
                    return;
                }
                if tx.send([0.; FRAME]).is_err() {
                    return;
                }
                let mut bytes = [0; 4 * FRAME];
                while reader.read_exact(&mut bytes).is_ok() {
                    let frame =
                        std::array::from_fn(|i| f32::from_le_bytes(bytes.as_chunks::<4>().0[i]));
                    if tx.send(frame).is_err() {
                        break;
                    }
                }
            })?;
        worker
            .output
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| "DeepFilterNet3 初始化失败")?;
        Ok(worker)
    }
    fn process(&mut self, frame: &mut Mono, strength: f32) -> Result<()> {
        let mut packet = [0u8; 4 * (1 + FRAME)];
        for (dest, x) in packet
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(std::iter::once(&strength).chain(frame.iter()))
        {
            *dest = x.to_le_bytes();
        }
        self.input.write_all(&packet)?;
        *frame = self
            .output
            .recv_timeout(Duration::from_millis(500))
            .map_err(|_| "DeepFilterNet3 未响应")?;
        Ok(())
    }
}
impl Drop for DeepFilter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
pub enum Noise {
    Off,
    Eco(Box<RnNoise>),
    Balanced(Box<Gtcrn>),
    Quality(DeepFilter),
}
impl Noise {
    pub fn new(mode: &str, exe: &Path) -> Result<Self> {
        let root = exe.with_file_name("AudioStudio");
        Ok(match mode {
            "Off" => Self::Off,
            "Eco" => Self::Eco(Box::new(RnNoise::new(&root)?)),
            "Balanced" => Self::Balanced(Box::new(Gtcrn::new(&root)?)),
            "Quality" => Self::Quality(DeepFilter::new(exe)?),
            _ => return Err("未知降噪模式".into()),
        })
    }
    pub fn process(&mut self, frame: &mut Mono, strength: f32) -> Result<()> {
        match self {
            Self::Off => {}
            Self::Eco(rn) => rn.process(frame, strength),
            Self::Balanced(gt) => gt.process(frame, strength)?,
            Self::Quality(df) => df.process(frame, strength)?,
        }
        Ok(())
    }
}

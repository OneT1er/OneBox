use super::{FRAME, Stereo, config::Config, dsp::Fifo};
use crate::{
    audio::{friendly_name, take_string},
    desktop::process_path,
};
use std::{sync::mpsc, time::Duration};
use windows::{
    Win32::{
        Foundation::*,
        Media::Audio::{Endpoints::IAudioMeterInformation, *},
        System::{
            Com::{StructuredStorage::*, *},
            Variant::VT_BLOB,
        },
    },
    core::{Error, HRESULT, HSTRING, Interface, Ref, Result, implement},
};

pub fn mta<T>(work: impl FnOnce() -> super::Result<T>) -> super::Result<T> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = work();
        CoUninitialize();
        result
    }
}
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub default: bool,
}
impl Endpoint {
    pub fn cable(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        name.contains("cable") || name.contains("virtual")
    }
    pub fn output(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        name.contains("cable input") && name.contains("vb-audio")
    }
}
#[derive(Debug, Clone)]
pub struct Process {
    pub pid: u32,
    pub path: String,
    pub active: bool,
    pub peak: f32,
}
pub fn resolve(settings: &Config, apps: &[Process]) -> Option<u32> {
    if settings.application_path.is_empty() {
        return None;
    }
    apps.iter()
        .filter(|p| p.path.eq_ignore_ascii_case(&settings.application_path))
        .max_by_key(|p| {
            let audible = p.peak > 0.00001;
            let preferred = p.pid == settings.application_pid;
            (
                audible,
                if audible { p.peak.to_bits() } else { 0 },
                p.active,
                preferred,
            )
        })
        .map(|app| app.pid)
}
pub fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
pub fn devices(flow: EDataFlow) -> Result<Vec<Endpoint>> {
    let e = enumerator()?;
    unsafe {
        let role = if flow == eCapture {
            eCommunications
        } else {
            eMultimedia
        };
        let default = e
            .GetDefaultAudioEndpoint(flow, role)
            .and_then(|d| d.GetId())
            .map(take_string)
            .unwrap_or_default();
        let list = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        let mut result = vec![];
        for i in 0..list.GetCount()? {
            let Ok(item) = list.Item(i) else { continue };
            let (Ok(name), Ok(id)) = (friendly_name(&item), item.GetId().map(take_string)) else {
                continue;
            };
            result.push(Endpoint {
                default: default == id,
                id,
                name,
            });
        }
        result.sort_by_key(|d| !d.default);
        Ok(result)
    }
}

pub fn applications() -> Result<Vec<Process>> {
    let e = enumerator()?;
    let mut apps: Vec<Process> = vec![];
    unsafe {
        let devices = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..devices.GetCount()? {
            let Ok(manager) = devices
                .Item(i)
                .and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
            else {
                continue;
            };
            let Ok(list) = manager.GetSessionEnumerator() else {
                continue;
            };
            for n in 0..list.GetCount().unwrap_or(0) {
                let Ok(session) = list
                    .GetSession(n)
                    .and_then(|s| s.cast::<IAudioSessionControl2>())
                else {
                    continue;
                };
                let Ok(pid) = session.GetProcessId() else {
                    continue;
                };
                if pid == 0 || pid == std::process::id() {
                    continue;
                }
                let Some(path) = process_path(pid) else {
                    continue;
                };
                let peak = session
                    .cast::<IAudioMeterInformation>()
                    .and_then(|m| m.GetPeakValue())
                    .unwrap_or_default();
                let active = session
                    .GetState()
                    .is_ok_and(|s| s == AudioSessionStateActive);
                if let Some(found) = apps.iter_mut().find(|a| a.pid == pid) {
                    found.peak = found.peak.max(peak);
                    found.active |= active;
                } else {
                    apps.push(Process {
                        pid,
                        path,
                        active,
                        peak,
                    });
                }
            }
        }
    }
    apps.sort_by(|a, b| b.peak.total_cmp(&a.peak).then_with(|| a.path.cmp(&b.path)));
    Ok(apps)
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completed(mpsc::SyncSender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Completed_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
}

// Process loopback only. Never substitute a loopback stream from the default
// render endpoint if the selected process disappears or activation fails.
fn process_audio(pid: u32) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // VT_BLOB borrows params for the call. It must not be PropVariantClear'd.
    let variant = PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of_val(&params) as u32,
                        pBlobData: (&raw mut params).cast(),
                    },
                },
                ..Default::default()
            }),
        },
    };
    let (tx, rx) = mpsc::sync_channel(1);
    let handler: IActivateAudioInterfaceCompletionHandler = Completed(tx).into();
    unsafe {
        let op = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&variant),
            &handler,
        )?;
        rx.recv_timeout(Duration::from_secs(4))
            .map_err(|_| Error::new(E_FAIL, "连接应用音频超时"))?;
        let mut hr = HRESULT(0);
        let mut audio = None;
        op.GetActivateResult(&mut hr, &mut audio)?;
        hr.ok()?;
        audio.ok_or_else(|| Error::from(E_POINTER))?.cast()
    }
}
fn endpoint_audio(id: &str) -> Result<IAudioClient> {
    unsafe {
        enumerator()?
            .GetDevice(&HSTRING::from(id))?
            .Activate(CLSCTX_ALL, None)
    }
}
fn init(client: &IAudioClient, millis: i64, process: bool) -> Result<()> {
    let format = WAVEFORMATEX {
        wFormatTag: 3,
        nChannels: 2,
        nSamplesPerSec: 48000,
        nAvgBytesPerSec: 384000,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let flags = if process {
        AUDCLNT_STREAMFLAGS_LOOPBACK
    } else {
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
    };
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags,
            millis * 10000,
            0,
            &format,
            None,
        )
    }
}
struct Stream(IAudioClient);
impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Stop();
        }
    }
}
pub struct Capture {
    reader: IAudioCaptureClient,
    _stream: Stream,
    fifo: Fifo,
}
impl Capture {
    pub fn microphone(id: &str) -> Result<Self> {
        Self::start(endpoint_audio(id)?, false)
    }
    pub fn music(pid: u32) -> Result<Self> {
        Self::start(process_audio(pid)?, true)
    }
    fn start(client: IAudioClient, process: bool) -> Result<Self> {
        init(&client, 40, process)?;
        unsafe {
            let reader = client.GetService()?;
            client.Start()?;
            Ok(Self {
                reader,
                _stream: Stream(client),
                fifo: Fifo::default(),
            })
        }
    }
    pub fn read(&mut self, out: &mut Stereo) -> Result<()> {
        unsafe {
            while self.reader.GetNextPacketSize()? != 0 {
                let (mut ptr, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.reader
                    .GetBuffer(&mut ptr, &mut n, &mut flags, None, None)?;
                if n == 0 {
                    break;
                }
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !ptr.is_null() {
                    // WASAPI guarantees the requested stereo float format and
                    // keeps the returned packet valid until ReleaseBuffer.
                    self.fifo
                        .push(std::slice::from_raw_parts(ptr.cast(), n as usize * 2));
                }
                self.reader.ReleaseBuffer(n)?;
            }
        }
        self.fifo.read(out);
        Ok(())
    }
}
pub struct Render {
    writer: IAudioRenderClient,
    stream: Stream,
    capacity: u32,
}
impl Render {
    pub fn new(id: &str, latency: i64) -> Result<Self> {
        let client = endpoint_audio(id)?;
        init(&client, latency, false)?;
        unsafe {
            let capacity = client.GetBufferSize()?;
            if capacity < FRAME as u32 {
                return Err(Error::new(E_FAIL, "音频缓冲区不足 10 毫秒"));
            }
            let writer: IAudioRenderClient = client.GetService()?;
            let _ = writer.GetBuffer(FRAME as u32)?;
            writer.ReleaseBuffer(FRAME as u32, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
            client.Start()?;
            Ok(Self {
                writer,
                stream: Stream(client),
                capacity,
            })
        }
    }
    pub fn ready(&self) -> Result<bool> {
        let queued = unsafe { self.stream.0.GetCurrentPadding()? };
        Ok(self.capacity.saturating_sub(queued) >= FRAME as u32 && queued < (FRAME * 3) as u32)
    }
    pub fn write(&self, samples: &Stereo) -> Result<()> {
        unsafe {
            let ptr = self.writer.GetBuffer(FRAME as u32)?;
            std::ptr::copy_nonoverlapping(samples.as_ptr().cast::<u8>(), ptr, size_of_val(samples));
            self.writer.ReleaseBuffer(FRAME as u32, 0)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route_only_to_vb_input() {
        let mut d = Endpoint {
            name: "CABLE Input (VB-Audio Virtual Cable)".into(),
            id: "1".into(),
            default: true,
        };
        assert!(d.cable() && d.output());
        d.name = "CABLE Output (VB-Audio Virtual Cable)".into();
        assert!(!d.output());
        d.name = "Headphones".into();
        assert!(!d.output() && !d.cable());
    }
    #[test]
    fn resolve_ignores_reused_pid_for_different_path() {
        let config = Config {
            application_path: "player.exe".into(),
            application_pid: 12,
            ..Default::default()
        };
        let mut apps = vec![Process {
            pid: 12,
            path: "other.exe".into(),
            peak: 1.,
            active: true,
        }];
        assert_eq!(resolve(&config, &apps), None);
        apps.push(Process {
            pid: 13,
            path: "Player.exe".into(),
            peak: 0.1,
            active: true,
        });
        assert_eq!(resolve(&config, &apps), Some(13));
    }
}

use super::{
    Result, Stereo,
    config::{Config, Effect},
};
use windows::{Win32::Media::MediaFoundation::*, core::HSTRING};

const MAX: usize = 120 * 48000 * 2;
pub struct Clip {
    pub id: String,
    samples: Vec<f32>,
    pos: usize,
}
impl Clip {
    pub fn decode(effect: Effect) -> Result<Self> {
        let path = std::path::Path::new(&effect.path);
        if !path.is_file() {
            return Err("音效文件不存在".into());
        }
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        }
        let result = read(path);
        unsafe {
            let _ = MFShutdown();
        }
        Ok(Self {
            id: effect.id,
            samples: result?,
            pos: 0,
        })
    }
    pub fn next(&mut self, config: &Config, dst: &mut Stereo) -> bool {
        let Some(effect) = config.sound_effects.iter().find(|s| s.id == self.id) else {
            return false;
        };
        let n = (self.samples.len() - self.pos).min(dst.len());
        for (out, x) in dst.iter_mut().zip(&self.samples[self.pos..self.pos + n]) {
            *out = x * effect.gain;
        }
        self.pos += n;
        self.pos < self.samples.len()
    }
}

fn read(path: &std::path::Path) -> Result<Vec<f32>> {
    let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let mut pcm = Vec::new();
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(stream, true)?;
        let format = MFCreateMediaType()?;
        format.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        format.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        format.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        format.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
        format.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000)?;
        reader.SetCurrentMediaType(stream, None, &format)?;
        let mut empty = 0;
        loop {
            let mut flags = 0;
            let mut sample = None;
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags
                & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0) as u32
                != 0
            {
                return Err("音效文件格式无效".into());
            }
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut ptr, None, Some(&mut len))?;
                if len as usize / 4 + pcm.len() > MAX || len % 8 != 0 {
                    buffer.Unlock()?;
                    return Err("音效最长支持 2 分钟的立体声音频".into());
                }
                if len > 0 && !ptr.is_null() {
                    let bytes = std::slice::from_raw_parts(ptr, len as usize);
                    pcm.extend(bytes.as_chunks::<4>().0.iter().map(|&b| {
                        let x = f32::from_le_bytes(b);
                        if x.is_finite() { x.clamp(-1., 1.) } else { 0. }
                    }));
                    empty = 0;
                }
                buffer.Unlock()?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            empty += 1;
            if empty > 100 {
                return Err("解码音效时没有返回数据".into());
            }
        }
    }
    if pcm.is_empty() {
        return Err("音效文件没有可播放的音频".into());
    }
    Ok(pcm)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decode_local_mono_wave_and_play_once() {
        let path = std::env::temp_dir().join(format!("音效-{:?}.wav", unsafe {
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        }));
        let mut bytes = b"RIFF".to_vec();
        bytes.extend(3236u32.to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(16000u32.to_le_bytes());
        bytes.extend(32000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(3200u32.to_le_bytes());
        for i in 0..1600 {
            bytes.extend((((i as f32 * 0.08).sin() * 10000.) as i16).to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
        let effect = Effect {
            path: path.to_str().unwrap().into(),
            id: "a".into(),
            gain: 0.5,
            ..Default::default()
        };
        let config = Config {
            sound_effects: vec![effect.clone()],
            ..Default::default()
        };
        let result = super::super::wasapi::mta(|| Clip::decode(effect));
        std::fs::remove_file(path).unwrap();
        let mut clip = result.unwrap();
        assert!(
            (9000..10240).contains(&clip.samples.len()),
            "{}",
            clip.samples.len()
        );
        let mut out = [0.; 960];
        assert!(clip.next(&config, &mut out));
        assert!(out.iter().any(|&x| x > 0.13) && out.iter().all(|&x| x.abs() < 0.2));
        for _ in 0..12 {
            clip.next(&config, &mut out);
        }
        assert!(!clip.next(&config, &mut out));
    }
}

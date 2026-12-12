use crate::prefs;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const KEY: &str = "AudioStudio.Settings";
pub const STOP: u32 = (6 << 16) | 0x30;
pub const LIMIT: usize = 64;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Effect {
    pub id: String,
    pub path: String,
    pub gain: f32,
    pub hotkey: u32,
}
impl Default for Effect {
    fn default() -> Self {
        Self {
            id: String::new(),
            path: String::new(),
            gain: 1.,
            hotkey: 0,
        }
    }
}
pub fn valid_key(value: u32) -> bool {
    let mods = value >> 16;
    let key = value & 0xffff;
    value == 0
        || (mods <= 15 && (1..=255).contains(&key) && (mods != 0 || (0x70..=0x87).contains(&key)))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Config {
    pub input_id: String,
    pub output_id: String,
    pub monitor_id: String,
    pub application_path: String,
    pub application_pid: u32,
    pub model: String,
    pub preset: String,
    pub denoise: bool,
    pub strength: f32,
    pub mic_gain: f32,
    pub music_gain: f32,
    pub soundpad_gain: f32,
    pub monitor_gain: f32,
    pub sound_effects: Vec<Effect>,
    pub soundpad_files: Vec<String>,
    pub microphone: bool,
    pub music: bool,
    pub eq: bool,
    pub bands: [f32; 10],
    pub custom_bands: [f32; 10],
    pub eq_preset: String,
    #[serde(skip)]
    pub explode: bool,
    pub explode_strength: f32,
    pub monitor: bool,
    pub monitor_point: usize,
    pub auto_start_audio: bool,
    #[serde(flatten)]
    pub(super) other: serde_json::Map<String, serde_json::Value>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            input_id: String::new(),
            output_id: String::new(),
            monitor_id: String::new(),
            application_path: String::new(),
            application_pid: 0,
            model: "Balanced".into(),
            preset: "Standard".into(),
            denoise: true,
            strength: 0.75,
            mic_gain: 1.,
            music_gain: 0.6,
            soundpad_gain: 0.8,
            monitor_gain: 0.25,
            sound_effects: vec![],
            soundpad_files: vec![],
            microphone: true,
            music: false,
            eq: false,
            bands: [0.; 10],
            custom_bands: [0.; 10],
            eq_preset: "Flat".into(),
            explode: false,
            explode_strength: 0.1,
            monitor: false,
            monitor_point: 3,
            auto_start_audio: false,
            other: Default::default(),
        }
    }
}
fn clamp(x: f32, lo: f32, hi: f32) -> f32 {
    if x.is_finite() { x.clamp(lo, hi) } else { lo }
}
impl Config {
    pub fn parse(json: &str) -> serde_json::Result<Self> {
        let mut value = serde_json::from_str::<serde_json::Value>(json)?;
        if let Some(obj) = value.as_object_mut() {
            obj.retain(|_, v| !v.is_null());
            for key in ["Bands", "CustomBands"] {
                if !obj
                    .get(key)
                    .and_then(|v| v.as_array())
                    .is_some_and(|v| v.len() == 10)
                {
                    obj.remove(key);
                }
            }
            if let Some(effects) = obj.get_mut("SoundEffects").and_then(|v| v.as_array_mut()) {
                effects.retain(|v| v.is_object());
            }
            obj.remove("Explode");
        }
        let mut config: Self = serde_json::from_value(value)?;
        config.normalize();
        Ok(config)
    }
    pub fn load() -> Self {
        prefs::get(KEY)
            .and_then(|s| Self::parse(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> super::Result<()> {
        let mut value = serde_json::to_value(self)?;
        value["Explode"] = false.into();
        prefs::set(KEY, value)?;
        Ok(())
    }
    pub fn mode(&self) -> &str {
        if self.denoise && self.microphone {
            &self.model
        } else {
            "Off"
        }
    }
    pub fn normalize(&mut self) {
        self.strength = clamp(self.strength, 0., 1.);
        self.mic_gain = clamp(self.mic_gain, 0., 3.);
        self.music_gain = clamp(self.music_gain, 0., 2.);
        self.soundpad_gain = clamp(self.soundpad_gain, 0., 2.);
        self.monitor_gain = clamp(self.monitor_gain, 0., 1.);
        self.monitor_point = self.monitor_point.min(4);
        self.explode_strength = clamp(self.explode_strength, 0.01, 1.);
        for x in self.bands.iter_mut().chain(&mut self.custom_bands) {
            *x = clamp(*x, -12., 12.);
        }
        self.model = match self.model.as_str() {
            "RNNoise" | "Eco" => "Eco",
            "DeepFilterNet3" | "Quality" => "Quality",
            "Off" => {
                self.denoise = false;
                "Off"
            }
            _ => "Balanced",
        }
        .into();
        if self.sound_effects.is_empty() {
            for (idx, path) in self.soundpad_files.drain(..).take(LIMIT).enumerate() {
                self.sound_effects.push(Effect {
                    path,
                    hotkey: if idx < 9 { STOP + 1 + idx as u32 } else { 0 },
                    ..Default::default()
                });
            }
        }
        self.soundpad_files.clear();
        self.sound_effects.retain(|s| !s.path.trim().is_empty());
        self.sound_effects.truncate(LIMIT);
        let mut keys = HashSet::from([STOP]);
        let mut ids = HashSet::new();
        for (index, sound) in self.sound_effects.iter_mut().enumerate() {
            if sound.id.trim().is_empty() || !ids.insert(sound.id.clone()) {
                let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }
                    .map(|v| format!("{v:?}").replace('-', "").to_lowercase())
                    .unwrap_or_else(|_| format!("sound-{index}"));
                sound.id = id;
                ids.insert(sound.id.clone());
            }
            sound.gain = clamp(sound.gain, 0., 2.);
            if !valid_key(sound.hotkey) || !keys.insert(sound.hotkey) {
                sound.hotkey = 0;
            }
        }
    }
    pub fn preset(&mut self, key: &str) {
        self.preset = key.to_string();
        let (mode, strength, mic) = match key {
            "Quiet" => ("Eco", 0.35, 1.),
            "Noisy" => ("Quality", 1., 1.),
            "Live" => ("Quality", 0.85, 1.15),
            "Custom" => return,
            _ => ("Balanced", 0.75, 1.),
        };
        self.model = mode.into();
        self.strength = strength;
        self.mic_gain = mic;
        self.denoise = true;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_existing_audio_settings_and_legacy_files() {
        let mut s=Config::parse(r#"{"CustomFlag":7,"Eq":true,"ApplicationPid":23,"InputId":"mic","Explode":true,"SoundpadFiles":["A.wav","B.wav"],"Model":"RNNoise","Bands":[1]}"#).unwrap();
        assert_eq!(s.mode(), "Eco");
        assert!(!s.explode && s.eq);
        assert_eq!(s.sound_effects[1].hotkey, STOP + 2);
        assert_eq!(s.application_pid, 23);
        assert_eq!(s.input_id, "mic");
        s.explode = true;
        s.preset("Live");
        assert_eq!(s.mode(), "Quality");
        let value = serde_json::to_value(&s).unwrap();
        assert_eq!(value["CustomFlag"], 7);
        assert!(value.get("Explode").is_none());
        assert_eq!(value["EqPreset"], "Flat");
    }
    #[test]
    fn no_duplicate_or_reserved_sound_keys() {
        let s=Config::parse(r#"{"SoundEffects":[{"Id":"same","Path":"a","Hotkey":112},{"Id":"same","Path":"b","Hotkey":112},{"Path":"c","Hotkey":393264}],"MicGain":9,"MonitorPoint":7}"#).unwrap();
        assert_eq!(s.mic_gain, 3.);
        assert_eq!(s.monitor_point, 4);
        assert_ne!(s.sound_effects[0].id, s.sound_effects[1].id);
        assert_eq!(s.sound_effects[1].hotkey, 0);
        assert_eq!(s.sound_effects[2].hotkey, 0);
    }
}

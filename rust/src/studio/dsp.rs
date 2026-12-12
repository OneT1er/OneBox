use super::{FRAME, Mono, Result, Stereo, config::Config, noise::Noise};
use std::collections::VecDeque;

pub const HZ: [f32; 10] = [
    31., 62., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];
fn finite(x: f32) -> f32 {
    if x.is_finite() { x } else { 0. }
}

#[derive(Default)]
struct Band {
    gain: f32,
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}
impl Band {
    fn new(hz: f32, gain: f32) -> Self {
        let omega = std::f64::consts::TAU * hz as f64 / 48000.;
        let a = 10f64.powf(gain as f64 / 40.);
        let alpha = omega.sin() / (2. * 1.1);
        let div = 1. + alpha / a;
        let middle = -2. * omega.cos() / div;
        Self {
            gain,
            b: [
                ((1. + alpha * a) / div) as f32,
                middle as f32,
                ((1. - alpha * a) / div) as f32,
            ],
            a: [middle as f32, ((1. - alpha / a) / div) as f32],
            z: [0.; 2],
        }
    }
    fn apply(&mut self, samples: &mut Mono) {
        if self.gain == 0. {
            return;
        }
        for x in samples {
            let y = self.b[0] * *x + self.z[0];
            self.z[0] = self.b[1] * *x - self.a[0] * y + self.z[1];
            self.z[1] = self.b[2] * *x - self.a[1] * y;
            *x = y;
        }
    }
}
pub struct Dsp {
    pub noise: Noise,
    bands: [Band; 10],
    eq_enabled: bool,
    limiter: f32,
}
impl Dsp {
    pub fn new(noise: Noise) -> Self {
        Self {
            noise,
            bands: Default::default(),
            eq_enabled: false,
            limiter: 1.,
        }
    }
    pub fn process(
        &mut self,
        s: &Config,
        mut mic: Mono,
        music: &Stereo,
        sound: &Stereo,
        output: &mut Stereo,
        monitor: &mut Stereo,
    ) -> Result<()> {
        for sample in &mut mic {
            *sample = if s.microphone { finite(*sample) } else { 0. };
        }
        let mut tap = |point, voice: &Mono| {
            if s.monitor_point == point {
                for (dst, &x) in monitor.as_chunks_mut::<2>().0.iter_mut().zip(voice) {
                    *dst = [x, x];
                }
            }
        };
        tap(0, &mic);
        if s.microphone && s.denoise {
            self.noise.process(&mut mic, s.strength)?;
        }
        tap(1, &mic);
        for x in &mut mic {
            *x = finite(*x) * s.mic_gain;
        }
        tap(2, &mic);
        if s.eq {
            for ((band, &gain), hz) in self.bands.iter_mut().zip(&s.bands).zip(HZ) {
                if !self.eq_enabled || band.gain != gain {
                    *band = Band::new(hz, gain);
                }
                band.apply(&mut mic);
            }
        }
        self.eq_enabled = s.eq;
        tap(3, &mic);
        for (i, mut voice) in mic.into_iter().enumerate() {
            if s.explode {
                let k = s.explode_strength;
                voice = voice * (1. - k) + (voice * (1. + 39. * k)).clamp(-0.8, 0.8) * k;
            }
            let mut peak = 0f32;
            for k in [2 * i, 2 * i + 1] {
                let bgm = if s.music { music[k] * s.music_gain } else { 0. };
                output[k] = finite(voice + bgm + sound[k] * s.soundpad_gain);
                peak = peak.max(output[k].abs());
            }
            let target = if peak > 0.95 { 0.95 / peak } else { 1. };
            self.limiter = target.min(self.limiter + 0.0002);
            for k in [2 * i, 2 * i + 1] {
                output[k] = (output[k] * self.limiter).clamp(-0.95, 0.95);
                let local = match (s.monitor, s.monitor_point) {
                    (true, 4) => output[k],
                    (true, _) => monitor[k] + sound[k] * s.soundpad_gain,
                    _ => sound[k] * s.soundpad_gain,
                };
                monitor[k] = finite(local * s.monitor_gain).clamp(-0.8, 0.8);
            }
        }
        Ok(())
    }
}

// Device clocks drift independently. Interpolate one stereo sample at the
// watermarks and discard stale audio after suspend instead of replaying it.
pub struct Fifo(VecDeque<[f32; 2]>);
impl Default for Fifo {
    fn default() -> Self {
        Self(VecDeque::with_capacity(48000))
    }
}
impl Fifo {
    pub fn push(&mut self, data: &[f32]) {
        for &[l, r] in data.as_chunks::<2>().0 {
            if self.0.len() >= 48000 {
                self.0.pop_front();
            }
            self.0.push_back([finite(l), finite(r)]);
        }
    }
    pub fn read(&mut self, out: &mut Stereo) {
        if self.0.len() > 6 * FRAME {
            self.0.drain(..self.0.len() - 3 * FRAME);
        }
        let n = self.0.len();
        let consume = if n > 3 * FRAME {
            FRAME + 1
        } else if (FRAME..FRAME + 16).contains(&n) {
            FRAME - 1
        } else {
            n.min(FRAME)
        };
        for (i, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            if consume < FRAME - 1 {
                *pair = self.0.get(i).copied().unwrap_or_default();
            } else {
                let index = i * (consume - 1);
                let a = index / (FRAME - 1);
                let b = (a + 1).min(consume - 1);
                let t = (index % (FRAME - 1)) as f32 / (FRAME - 1) as f32;
                *pair =
                    std::array::from_fn(|ch| self.0[a][ch] + t * (self.0[b][ch] - self.0[a][ch]));
            }
        }
        self.0.drain(..consume);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(s: &Config, voice: f32, music: &Stereo, sound: &Stereo) -> (Stereo, Stereo) {
        let mut dsp = Dsp::new(Noise::Off);
        let mut out = [0.; 960];
        let mut local = out;
        dsp.process(s, [voice; 480], music, sound, &mut out, &mut local)
            .unwrap();
        (out, local)
    }
    #[test]
    fn music_keeps_stereo_and_monitor_taps_do_not_double_effects() {
        let mut s = Config {
            mic_gain: 2.,
            music: true,
            music_gain: 1.,
            soundpad_gain: 1.,
            monitor: true,
            monitor_gain: 1.,
            ..Default::default()
        };
        let mut bgm = [0.; 960];
        bgm[0] = 0.1;
        bgm[1] = -0.1;
        let sound = [0.1; 960];
        for (point, expected) in [0.2, 0.2, 0.3, 0.3, 0.4].into_iter().enumerate() {
            s.monitor_point = point;
            let (out, local) = run(&s, 0.1, &bgm, &sound);
            assert!((out[0] - 0.4).abs() < 0.0001 && (out[1] - 0.2).abs() < 0.0001);
            assert!((local[0] - expected).abs() < 0.0001);
        }
        s.monitor = false;
        assert_eq!(run(&s, 0.1, &bgm, &sound).1, sound);
    }
    #[test]
    fn limiter_and_effects_keep_invalid_inputs_out_of_mix() {
        let mut s = Config {
            eq: true,
            bands: [12.; 10],
            explode: true,
            music: true,
            monitor: true,
            ..Default::default()
        };
        let mut music = [100.; 960];
        music[0] = f32::NAN;
        let (out, local) = run(&s, 2., &music, &[0.; 960]);
        assert!(out.iter().all(|x| x.abs() <= 0.95));
        assert!(local.iter().all(|x| x.abs() <= 0.8));
        s.music = false;
        assert_eq!(run(&s, f32::NAN, &music, &[0.; 960]).0, [0.; 960]);
    }
    #[test]
    fn fifo_discards_stale_samples_and_corrects_clock() {
        let mut q = Fifo::default();
        q.push(&[0.2; 9600]);
        q.push(&[0.3; 2880]);
        let mut out = [0.; 960];
        q.read(&mut out);
        assert_eq!(out, [0.3; 960]);
        q.read(&mut out);
        q.read(&mut out);
        assert_eq!(q.0.len(), 1);
        q.read(&mut out);
        assert_eq!(&out[2..], &[0.; 958]);
    }
    #[test]
    fn centered_peaking_eq_tracks_gain_across_frames() {
        let mut eq = Band::new(1000., 6.);
        let signal: Mono = std::array::from_fn(|i| (i as f32 * std::f32::consts::TAU / 48.).sin());
        let mut samples = signal;
        eq.apply(&mut samples);
        samples = signal;
        eq.apply(&mut samples);
        assert!((samples[12] - 1.995).abs() < 0.01);
    }
}

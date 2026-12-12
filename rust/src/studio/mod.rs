pub mod config;
pub mod control;
mod dsp;
mod engine;
mod eq;
mod gtcrn;
mod noise;
mod sound;
mod wasapi;
pub mod window;
const FRAME: usize = 480;
type Mono = [f32; FRAME];
type Stereo = [f32; FRAME * 2];
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn test_models() -> Result<()> {
    let exe = std::env::current_exe()?;
    for name in ["Off", "Eco", "Balanced", "Quality"] {
        let mut noise = noise::Noise::new(name, &exe)?;
        let mut peak = 0f32;
        let mut elapsed = Vec::new();
        let clock = std::time::Instant::now();
        for frame in 0..128 {
            std::thread::sleep(
                std::time::Duration::from_millis(frame as u64 * 10).saturating_sub(clock.elapsed()),
            );
            let mut wave: Mono = std::array::from_fn(|i| {
                let t = (frame * FRAME + i) as f32 / 48000.;
                0.25 * (t * std::f32::consts::TAU * 224.).sin() + 0.05 * (t * 4073.).sin()
            });
            let start = std::time::Instant::now();
            noise.process(&mut wave, 0.75)?;
            if frame >= 8 {
                elapsed.push(start.elapsed().as_secs_f64() * 1000.);
            }
            for x in wave {
                if !x.is_finite() {
                    return Err(format!("{name}: 输出异常").into());
                }
                peak = peak.max(x.abs());
            }
        }
        if !(0.00001..2.).contains(&peak) {
            return Err(format!("{name}: peak={peak}").into());
        }
        elapsed.sort_by(f64::total_cmp);
        println!(
            "{name} peak={peak:.3} p50={:.3} ms p95={:.3} ms max={:.3} ms over10ms={}/120",
            elapsed[60],
            elapsed[113],
            elapsed[119],
            elapsed.iter().filter(|&&v| v > 10.).count()
        );
    }
    Ok(())
}

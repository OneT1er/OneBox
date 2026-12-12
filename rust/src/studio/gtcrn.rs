//! Streaming 16 kHz GTCRN adapter. The engine's unit is always 10 ms at 48 kHz.
use super::{Mono, Result};
use ort::{session::Session, value::TensorRef};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{collections::VecDeque, f32::consts::PI, path::Path, sync::Arc};

const WINDOW: usize = 512;
const HOP: usize = WINDOW / 2;
const BINS: usize = HOP + 1;
const TAPS: usize = 63;

pub struct Gtcrn {
    session: Session,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    conv: Vec<f32>,
    tra: Vec<f32>,
    inter: Vec<f32>,
    window: [f32; WINDOW],
    overlap: [f32; WINDOW],
    filter: [f32; TAPS],
    history: [f32; TAPS],
    cursor: usize,
    dry: VecDeque<f32>,
    input: VecDeque<f32>,
    output: VecDeque<f32>,
    last: f32,
}
impl Gtcrn {
    pub fn new(root: &Path) -> Result<Self> {
        let _ = ort::init_from(root.join("Native/onnxruntime.dll"))?.commit();
        let session = Session::builder()?
            .with_intra_threads(1)?
            .with_inter_threads(1)?
            .with_execution_providers([ort::ep::CPU::default()
                .with_arena_allocator(false)
                .build()])?
            .commit_from_file(root.join("Models/gtcrn_simple.onnx"))?;
        let mut fft = FftPlanner::new();
        let forward = fft.plan_fft_forward(WINDOW);
        let inverse = fft.plan_fft_inverse(WINDOW);
        let scratch = vec![
            Complex32::default();
            forward
                .get_inplace_scratch_len()
                .max(inverse.get_inplace_scratch_len())
        ];
        let mut filter: [f32; TAPS] = std::array::from_fn(|i| {
            let x = (i as f32 - 31.) * PI;
            let sinc = if i == 31 { 1. / 3. } else { (x / 3.).sin() / x };
            sinc * (0.54 - 0.46 * (2. * PI * i as f32 / 62.).cos())
        });
        let sum = filter.iter().sum::<f32>();
        for x in &mut filter {
            *x /= sum;
        }
        let mut dry = VecDeque::with_capacity(1920);
        dry.resize(1440, 0.);
        Ok(Self {
            session,
            forward,
            inverse,
            scratch,
            filter,
            dry,
            window: std::array::from_fn(|i| (PI * i as f32 / 511.).sin()),
            overlap: [0.; WINDOW],
            history: [0.; TAPS],
            cursor: 0,
            last: 0.,
            conv: vec![0.; 2 * 16 * 16 * 33],
            tra: vec![0.; 2 * 3 * 16],
            inter: vec![0.; 2 * 33 * 16],
            input: VecDeque::with_capacity(768),
            output: VecDeque::with_capacity(512),
        })
    }
    pub fn process(&mut self, samples: &mut Mono, strength: f32) -> Result<()> {
        self.dry.extend(samples.iter().copied());
        for group in samples.as_chunks::<3>().0 {
            for &x in group {
                self.history[self.cursor] = x;
                self.cursor = (self.cursor + 1) % TAPS;
            }
            let ordered = self.history[self.cursor..]
                .iter()
                .chain(&self.history[..self.cursor]);
            self.input
                .push_back(ordered.zip(&self.filter).map(|(x, y)| x * y).sum());
        }
        while self.input.len() >= WINDOW {
            self.infer()?;
        }
        for group in samples.as_chunks_mut::<3>().0 {
            let next = self.output.pop_front().unwrap_or(0.);
            for (phase, x) in group.iter_mut().enumerate() {
                let wet = self.last + (next - self.last) * (phase + 1) as f32 / 3.;
                *x = wet * strength + self.dry.pop_front().unwrap_or(0.) * (1. - strength);
            }
            self.last = next;
        }
        Ok(())
    }
    fn infer(&mut self) -> Result<()> {
        let mut bins: [Complex32; WINDOW] =
            std::array::from_fn(|i| Complex32::new(self.input[i] * self.window[i], 0.));
        self.input.drain(..HOP);
        self.forward
            .process_with_scratch(&mut bins, &mut self.scratch);
        let mut mix = [0.; BINS * 2];
        for (pair, sample) in mix.as_chunks_mut::<2>().0.iter_mut().zip(&bins) {
            *pair = [sample.re, sample.im];
        }
        let out = self.session.run(ort::inputs![
            "mix"=>TensorRef::from_array_view(([1,257,1,2],mix.as_slice()))?,
            "conv_cache"=>TensorRef::from_array_view(([2,1,16,16,33],self.conv.as_slice()))?,
            "tra_cache"=>TensorRef::from_array_view(([2,3,1,1,16],self.tra.as_slice()))?,
            "inter_cache"=>TensorRef::from_array_view(([2,1,33,16],self.inter.as_slice()))?
        ])?;
        if out.len() != 4 {
            return Err("GTCRN 输出数量不匹配".into());
        }
        let (_, enhanced) = out[0].try_extract_tensor::<f32>()?;
        if enhanced.len() != BINS * 2 {
            return Err("GTCRN 频谱长度不匹配".into());
        }
        for (idx, cache) in [&mut self.conv, &mut self.tra, &mut self.inter]
            .into_iter()
            .enumerate()
        {
            let (_, data) = out[idx + 1].try_extract_tensor::<f32>()?;
            if data.len() != cache.len() {
                return Err("GTCRN 缓存形状不匹配".into());
            }
            cache.copy_from_slice(data);
        }
        for (bin, &[re, im]) in bins.iter_mut().zip(enhanced.as_chunks::<2>().0) {
            *bin = Complex32::new(re, im);
        }
        for i in BINS..WINDOW {
            bins[i] = bins[WINDOW - i].conj();
        }
        self.inverse
            .process_with_scratch(&mut bins, &mut self.scratch);
        for ((value, bin), window) in self.overlap.iter_mut().zip(&bins).zip(&self.window) {
            *value += bin.re * window / WINDOW as f32;
        }
        self.output.extend(&self.overlap[..HOP]);
        self.overlap.copy_within(HOP.., 0);
        self.overlap[HOP..].fill(0.);
        Ok(())
    }
}

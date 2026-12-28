//! Bounded SDR RGB scope accumulation extracted from the local Studio color engine.
//! Input is packed display-referred RGB8, not raw YUV, HDR, or a calibrated signal.
use crate::EnvelopeError;
type R<T> = Result<T, Box<dyn std::error::Error>>;
pub const WAVE_W: usize = 64;
pub const WAVE_H: usize = 256;
pub const VECTOR_N: usize = 128;
pub struct Scopes {
    pub pixels: u64,
    pub histogram: [[u32; 256]; 3],
    pub waveform: Vec<u32>,
    pub parade: [Vec<u32>; 3],
    pub vectors: Vec<u32>,
}
impl Scopes {
    pub fn build(rgb: &[u8], w: u32, h: u32) -> R<Self> {
        if w == 0
            || h == 0
            || w > 1920
            || h > 1920
            || w * h > 1920 * 1080
            || rgb.len() != w as usize * h as usize * 3
        {
            return Err(EnvelopeError("scope RGB geometry").into());
        }
        let mut s = Self {
            pixels: u64::from(w) * u64::from(h),
            histogram: [[0; 256]; 3],
            waveform: vec![0; WAVE_W * WAVE_H],
            parade: std::array::from_fn(|_| vec![0; WAVE_W * WAVE_H]),
            vectors: vec![0; VECTOR_N * VECTOR_N],
        };
        for (i, p) in rgb.chunks_exact(3).enumerate() {
            let x = i % w as usize * WAVE_W / w as usize;
            let l = 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]);
            let y = l.round().clamp(0., 255.) as usize;
            s.waveform[y * WAVE_W + x] += 1;
            for c in 0..3 {
                s.histogram[c][p[c] as usize] += 1;
                s.parade[c][p[c] as usize * WAVE_W + x] += 1
            }
            let cb = (f32::from(p[2]) - l) / (2. * (1. - 0.0722)) / 255.;
            let cr = (f32::from(p[0]) - l) / (2. * (1. - 0.2126)) / 255.;
            let cx = ((cb + 0.5) * (VECTOR_N - 1) as f32)
                .round()
                .clamp(0., (VECTOR_N - 1) as f32) as usize;
            let cy = ((cr + 0.5) * (VECTOR_N - 1) as f32)
                .round()
                .clamp(0., (VECTOR_N - 1) as f32) as usize;
            s.vectors[cy * VECTOR_N + cx] += 1;
        }
        Ok(s)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scopes_count_and_gray_center() {
        let s = Scopes::build(&[0, 0, 0, 128, 128, 128, 255, 255, 255], 3, 1).unwrap();
        assert_eq!(s.histogram[0][128], 1);
        assert_eq!(s.waveform.iter().sum::<u32>(), 3);
        assert_eq!(s.vectors[64 * 128 + 64], 3);
        for p in s.parade {
            assert_eq!(p.iter().sum::<u32>(), 3)
        }
    }
}

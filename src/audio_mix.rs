//! Bounded native audio mixer. Lossless stereo PCM, sample-domain routing.
//! No resampling, effects, normalization or limiter yet.
use crate::EnvelopeError;
pub type Stereo = [f32; 2];
pub const RATE: u32 = 48_000;
pub const MAX_FRAMES: usize = RATE as usize * 30;
pub const MAX_LANES: usize = 7;

#[derive(Clone, Debug)]
pub struct AudioLane {
    pub source: Vec<Stereo>,
    pub offset: usize,
    pub start: usize,
    pub length: usize,
    pub gain: f32,
    pub fade: usize,
}
#[derive(Debug)]
pub struct Mixed {
    pub master: Vec<Stereo>,
    pub stems: Vec<Vec<Stereo>>,
    pub peak: f32,
}
pub fn mix(frames: usize, lanes: &[AudioLane]) -> Result<Mixed, EnvelopeError> {
    if frames == 0 || frames > MAX_FRAMES || lanes.is_empty() || lanes.len() > MAX_LANES {
        return Err(EnvelopeError("Invalid bounded mix size"));
    }
    for lane in lanes {
        if lane.length == 0
            || lane.source.len() > MAX_FRAMES * 2
            || lane
                .offset
                .checked_add(lane.length)
                .is_none_or(|n| n > lane.source.len())
            || lane
                .start
                .checked_add(lane.length)
                .is_none_or(|n| n > frames)
            || !lane.gain.is_finite()
            || !(0.0..=3.0).contains(&lane.gain)
            || lane.fade > lane.length / 2
            || lane.fade > RATE as usize * 5
            || lane
                .source
                .iter()
                .flatten()
                .any(|x| !x.is_finite() || x.abs() > 1.0)
        {
            return Err(EnvelopeError("Invalid audio lane"));
        }
    }
    let mut master = vec![[0.0_f32; 2]; frames];
    let mut stems = Vec::with_capacity(lanes.len());
    for lane in lanes {
        let mut stem = vec![[0.0; 2]; frames];
        for j in 0..lane.length {
            // FFmpeg linear afade convention: initial sample 0, at n=N full,
            // fade-out begins at length-N; the exclusive endpoint is zero.
            let envelope = if lane.fade == 0 {
                1.0
            } else {
                (j as f32 / lane.fade as f32).min(1.0)
                    * ((lane.length - j) as f32 / lane.fade as f32).min(1.0)
            };
            let src = lane.source[lane.offset + j];
            let dst = &mut master[lane.start + j];
            let sample = [src[0] * lane.gain * envelope, src[1] * lane.gain * envelope];
            dst[0] += sample[0];
            dst[1] += sample[1];
            stem[lane.start + j] = sample;
        }
        stems.push(stem);
    }
    let peak = master.iter().flatten().fold(0.0_f32, |p, v| p.max(v.abs()));
    if peak > 0.95 || stems.iter().flatten().flatten().any(|v| v.abs() > 0.95) {
        return Err(EnvelopeError("Mix exceeds bounded headroom; reduce gain"));
    }
    Ok(Mixed {
        master,
        stems,
        peak,
    })
}

// Only PCM16 48k mono/stereo RIFF/WAVE. Respect chunk lengths, padding and format.
// Keep the original source bytes; writing is deliberately separate.
pub fn decode_pcm16(bytes: &[u8]) -> Result<Vec<Stereo>, EnvelopeError> {
    let bad = EnvelopeError("Invalid or unsupported PCM16 WAV");
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad);
    }
    let u32at = |p: usize| -> Result<u32, EnvelopeError> {
        Ok(u32::from_le_bytes(
            bytes.get(p..p + 4).ok_or(bad.clone())?.try_into().unwrap(),
        ))
    };
    if u32at(4)? as usize != bytes.len() - 8 {
        return Err(bad);
    }
    let mut p = 12;
    let mut format = None;
    let mut data = None;
    while p < bytes.len() {
        if p + 8 > bytes.len() {
            return Err(bad);
        }
        let len = u32at(p + 4)? as usize;
        let end = p
            .checked_add(8)
            .and_then(|n| n.checked_add(len))
            .ok_or(bad.clone())?;
        let chunk = bytes.get(p + 8..end).ok_or(bad.clone())?;
        if &bytes[p..p + 4] == b"fmt " {
            if format.is_some() || len != 16 {
                return Err(bad);
            }
            let a = |n| u16::from_le_bytes(chunk[n..n + 2].try_into().unwrap());
            let b = |n| u32::from_le_bytes(chunk[n..n + 4].try_into().unwrap());
            let ch = a(2);
            if a(0) != 1
                || !matches!(ch, 1 | 2)
                || b(4) != RATE
                || b(8) != RATE * u32::from(ch) * 2
                || a(12) != ch * 2
                || a(14) != 16
            {
                return Err(bad);
            }
            format = Some(ch as usize);
        } else if &bytes[p..p + 4] == b"data" {
            if data.is_some() {
                return Err(bad);
            }
            data = Some(chunk);
        }
        p = end.checked_add(len % 2).ok_or(bad.clone())?;
        if p > bytes.len() {
            return Err(bad);
        }
    }
    let ch = format.ok_or(bad.clone())?;
    let data = data.ok_or(bad.clone())?;
    if data.is_empty() || data.len() % (2 * ch) != 0 || data.len() / (2 * ch) > MAX_FRAMES * 2 {
        return Err(bad);
    }
    Ok(data
        .chunks_exact(2 * ch)
        .map(|c| {
            let left = i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0;
            // Only explicit stereo supported for parity. Mono mapped equally to both.
            let right = if ch == 2 {
                i16::from_le_bytes([c[2], c[3]]) as f32 / 32768.0
            } else {
                left
            };
            [left, right]
        })
        .collect())
}
pub fn encode_pcm16(samples: &[Stereo]) -> Result<Vec<u8>, EnvelopeError> {
    if samples.is_empty()
        || samples.len() > MAX_FRAMES
        || samples
            .iter()
            .flatten()
            .any(|x| !x.is_finite() || *x < -1.0 || *x >= 1.0)
    {
        return Err(EnvelopeError("Invalid WAV output"));
    }
    let size = (samples.len() * 4) as u32;
    let mut bytes = Vec::with_capacity(size as usize + 44);
    bytes.extend(b"RIFF");
    bytes.extend((size + 36).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(RATE.to_le_bytes());
    bytes.extend((RATE * 4).to_le_bytes());
    bytes.extend(4u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(size.to_le_bytes());
    for v in samples.iter().flatten() {
        bytes.extend(((*v * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes())
    }
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn lane(start: usize, offset: usize, length: usize, gain: f32, fade: usize) -> AudioLane {
        AudioLane {
            source: (0..16)
                .map(|i| [i as f32 / 32., -(i as f32) / 32.])
                .collect(),
            offset,
            start,
            length,
            gain,
            fade,
        }
    }
    #[test]
    fn exact_trim_gain_offsets_and_stems() {
        let m = mix(12, &[lane(2, 3, 5, 0.5, 0), lane(4, 1, 4, 0.25, 0)]).unwrap();
        assert_eq!(m.master.len(), 12);
        assert_eq!(m.stems[0][1], [0., 0.]);
        assert_eq!(m.stems[0][2], [3. / 64., -3. / 64.]);
        assert_eq!(m.stems[0][7], [0., 0.]);
        assert_eq!(m.master[4][0], 5. / 64. + 1. / 128.);
        assert_eq!(m.master[8], [0., 0.]);
        assert!(m
            .master
            .iter()
            .enumerate()
            .all(|(i, s)| s[0] == m.stems.iter().map(|v| v[i][0]).sum::<f32>()));
    }
    #[test]
    fn fade_boundaries_and_silence() {
        let mut a = lane(1, 0, 8, 1., 2);
        a.source = vec![[0.5, -0.5]; 16];
        let m = mix(10, &[a]).unwrap();
        assert_eq!(
            m.master.iter().map(|s| s[0]).collect::<Vec<_>>(),
            vec![0., 0., 0.25, 0.5, 0.5, 0.5, 0.5, 0.5, 0.25, 0.]
        );
    }
    #[test]
    fn rejects_bad_input_and_overload() {
        for a in [
            lane(9, 0, 4, 1., 0),
            lane(0, 15, 4, 1., 0),
            lane(0, 0, 2, 1., 2),
            lane(0, 0, 2, f32::NAN, 0),
            lane(usize::MAX, 0, 2, 1., 0),
        ] {
            assert!(mix(10, &[a]).is_err());
        }
        let mut a = lane(0, 0, 4, 2., 0);
        a.source = vec![[0.7, 0.7]; 16];
        assert!(mix(10, &[a]).is_err());
        assert!(mix(MAX_FRAMES + 1, &[lane(0, 0, 4, 1., 0)]).is_err());
    }
    #[test]
    fn pcm_roundtrip_and_invalid_chunks() {
        let x = vec![[0.25, -0.125], [-1., 32767. / 32768.]];
        let b = encode_pcm16(&x).unwrap();
        assert_eq!(decode_pcm16(&b).unwrap(), x);
        assert!(decode_pcm16(&b[..b.len() - 1]).is_err());
        let mut broken = b.clone();
        broken[24..28].copy_from_slice(&44100u32.to_le_bytes());
        assert!(decode_pcm16(&broken).is_err());
        let mut broken = b;
        broken[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode_pcm16(&broken).is_err());
    }
}

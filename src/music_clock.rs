use crate::EnvelopeError;
pub const PPQ: u64 = 960;
#[derive(Clone, Copy, Debug)]
pub struct TempoPoint {
    pub tick: u64,
    pub us_per_quarter: u32,
}
// Keep sample and musical clocks independent of render buffering. Accumulate exact
// rational duration, then round once (ties to even) at the endpoint.
const MAX_TICKS: u64 = 1_000_000_000;
const MAX_SECONDS: u128 = 24 * 60 * 60;
fn sample_rate(rate: u32) -> Result<u128, EnvelopeError> {
    if !(8000..=192000).contains(&rate) {
        return Err(EnvelopeError("Unsupported sample rate"));
    }
    Ok(u128::from(rate))
}
fn rounded_samples(num: u128, den: u128, rate: u128) -> Result<u64, EnvelopeError> {
    let q = num / den;
    let r = num % den;
    let rounded = q + u128::from(r * 2 > den || (r * 2 == den && q % 2 == 1));
    if rounded > MAX_SECONDS * rate {
        return Err(EnvelopeError("Timeline exceeds 24 hours"));
    }
    u64::try_from(rounded).map_err(|_| EnvelopeError("Sample index overflow"))
}
pub fn sample_at_tick(map: &[TempoPoint], tick: u64, rate: u32) -> Result<u64, EnvelopeError> {
    let rate = sample_rate(rate)?;
    if !(1..=128).contains(&map.len())
        || map[0].tick != 0
        || tick > MAX_TICKS
        || map
            .iter()
            .any(|p| p.tick > MAX_TICKS || !(200_000..=8_000_000).contains(&p.us_per_quarter))
        || map.windows(2).any(|pts| pts[0].tick >= pts[1].tick)
    {
        return Err(EnvelopeError("Invalid bounded tempo map"));
    }
    let mut weighted_ticks = 0_u128;
    for (i, p) in map.iter().enumerate() {
        if p.tick >= tick {
            break;
        }
        let end = map.get(i + 1).map_or(tick, |n| tick.min(n.tick));
        weighted_ticks += u128::from(end - p.tick) * u128::from(p.us_per_quarter);
    }
    rounded_samples(weighted_ticks * rate, u128::from(PPQ) * 1_000_000, rate)
}
pub fn sample_at_frame(
    frame: u64,
    fps_num: u32,
    fps_den: u32,
    rate: u32,
) -> Result<u64, EnvelopeError> {
    let rate = sample_rate(rate)?;
    if fps_den == 0
        || fps_den > 100_000
        || fps_num < fps_den
        || u64::from(fps_num) > 240 * u64::from(fps_den)
    {
        return Err(EnvelopeError("Invalid rational video frame rate"));
    }
    rounded_samples(
        u128::from(frame) * u128::from(fps_den) * rate,
        u128::from(fps_num),
        rate,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn tempo(tick: u64, us_per_quarter: u32) -> TempoPoint {
        TempoPoint {
            tick,
            us_per_quarter,
        }
    }
    #[test]
    fn exact_music_clock_and_tempo_change() {
        let map = [tempo(0, 500000), tempo(3840, 600000)];
        assert_eq!(sample_at_tick(&map, 0, 48000).unwrap(), 0);
        assert_eq!(sample_at_tick(&map, 960, 48000).unwrap(), 24000);
        assert_eq!(sample_at_tick(&map, 3840, 48000).unwrap(), 96000);
        assert_eq!(sample_at_tick(&map, 4800, 48000).unwrap(), 124800);
    }
    #[test]
    fn fractional_ticks_round_once_without_accumulated_drift() {
        let a = [tempo(0, 456789)];
        let b = [
            tempo(0, 456789),
            tempo(1, 456789),
            tempo(2, 456789),
            tempo(17, 456789),
        ];
        assert_eq!(sample_at_tick(&a, 192000, 44100).unwrap(), 4028879);
        assert_eq!(
            sample_at_tick(&a, 192000, 44100),
            sample_at_tick(&b, 192000, 44100)
        );
        assert_eq!(sample_at_tick(&a, 1, 44100).unwrap(), 21);
    }
    #[test]
    fn exact_video_frame_mapping_including_ntsc() {
        assert_eq!(sample_at_frame(24, 24, 1, 48000).unwrap(), 48000);
        assert_eq!(sample_at_frame(30, 30000, 1001, 48000).unwrap(), 48048);
        assert_eq!(sample_at_frame(1, 30000, 1001, 48000).unwrap(), 1602);
    }
    #[test]
    fn rejects_invalid_maps_and_overflow() {
        for map in [
            vec![],
            vec![tempo(1, 500000)],
            vec![tempo(0, 0)],
            vec![tempo(0, 500000), tempo(0, 500000)],
            vec![tempo(0, 500000), tempo(100, 500000), tempo(10, 500000)],
        ] {
            assert!(sample_at_tick(&map, 100, 48000).is_err());
        }
        assert!(sample_at_tick(&[tempo(0, 500000)], u64::MAX, 48000).is_err());
        assert!(sample_at_tick(&[tempo(0, 500000)], 1, 0).is_err());
        assert!(sample_at_frame(1, 0, 1, 48000).is_err());
        assert!(sample_at_frame(1, 24, 0, 48000).is_err());
        assert!(sample_at_frame(u64::MAX, 24, 1, 48000).is_err());
    }
}

//! Native preview transport foundation. Audio sample position is authoritative.
//! This is a transport state machine, not a decoder or GPU compositor.
use crate::{music_clock, EnvelopeError};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewPosition {
    pub sample: u64,
    pub frame: u64,
    pub playing: bool,
    pub revision: u64,
}
#[derive(Debug)]
pub struct PreviewTransport {
    rate: u32,
    fps_num: u32,
    fps_den: u32,
    frames: u64,
    duration: u64,
    sample: u64,
    anchor_sample: u64,
    anchor_device: u64,
    last_device: u64,
    playing: bool,
    looped: bool,
    revision: u64,
}
impl PreviewTransport {
    pub fn new(frames: u64, fps_num: u32, fps_den: u32, rate: u32) -> Result<Self, EnvelopeError> {
        if frames == 0 {
            return Err(EnvelopeError("Empty preview"));
        }
        let duration = music_clock::sample_at_frame(frames, fps_num, fps_den, rate)?;
        if duration == 0 {
            return Err(EnvelopeError("Empty preview"));
        }
        Ok(Self {
            rate,
            fps_num,
            fps_den,
            frames,
            duration,
            sample: 0,
            anchor_sample: 0,
            anchor_device: 0,
            last_device: 0,
            playing: false,
            looped: false,
            revision: 0,
        })
    }
    pub fn frame_start(&self, frame: u64) -> Result<u64, EnvelopeError> {
        if frame > self.frames {
            return Err(EnvelopeError("Frame outside timeline"));
        }
        music_clock::sample_at_frame(frame, self.fps_num, self.fps_den, self.rate)
    }
    // Binary search using the same rounded frame boundaries as the render clock.
    // This avoids a separate floating-point frame clock on scrubs or fractional fps.
    pub fn position(&self) -> Result<PreviewPosition, EnvelopeError> {
        let mut lo = 0;
        let mut hi = self.frames;
        while lo + 1 < hi {
            let mid = lo + (hi - lo) / 2;
            if self.frame_start(mid)? <= self.sample {
                lo = mid
            } else {
                hi = mid
            }
        }
        Ok(PreviewPosition {
            sample: self.sample,
            frame: lo,
            playing: self.playing,
            revision: self.revision,
        })
    }
    pub fn play(&mut self, device_sample: u64) {
        if self.sample == self.duration {
            self.sample = 0
        }
        self.anchor_sample = self.sample;
        self.anchor_device = device_sample;
        self.last_device = device_sample;
        self.playing = true;
    }
    pub fn tick(&mut self, device_sample: u64) -> Result<PreviewPosition, EnvelopeError> {
        if self.playing {
            if device_sample < self.last_device {
                return Err(EnvelopeError(
                    "Nonmonotonic device clock; re-anchor transport",
                ));
            }
            self.last_device = device_sample;
            let elapsed =
                u128::from(device_sample - self.anchor_device) + u128::from(self.anchor_sample);
            if self.looped {
                self.sample = (elapsed % u128::from(self.duration)) as u64;
            } else {
                self.sample = elapsed.min(u128::from(self.duration)) as u64;
                if self.sample == self.duration {
                    self.playing = false
                }
            }
        }
        self.position()
    }
    pub fn pause(&mut self, device_sample: u64) -> Result<PreviewPosition, EnvelopeError> {
        self.tick(device_sample)?;
        self.playing = false;
        self.position()
    }
    pub fn seek(
        &mut self,
        frame: u64,
        device_sample: u64,
    ) -> Result<PreviewPosition, EnvelopeError> {
        self.sample = self.frame_start(frame)?;
        self.anchor_sample = self.sample;
        self.anchor_device = device_sample;
        self.last_device = device_sample;
        if self.sample == self.duration && !self.looped {
            self.playing = false
        }
        self.position()
    }
    pub fn set_loop(
        &mut self,
        enabled: bool,
        device_sample: u64,
    ) -> Result<PreviewPosition, EnvelopeError> {
        self.tick(device_sample)?;
        self.looped = enabled;
        if enabled && self.sample == self.duration {
            self.sample = 0
        }
        self.anchor_sample = self.sample;
        self.anchor_device = device_sample;
        self.last_device = device_sample;
        self.position()
    }
    // Increment on edit / source swap. Asynchronous decoder results must match
    // this revision AND the requested frame before the UI displays them.
    pub fn invalidate(&mut self) -> Result<u64, EnvelopeError> {
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or(EnvelopeError("Preview revision overflow"))?;
        Ok(self.revision)
    }
    pub fn accepts_frame(&self, revision: u64, frame: u64) -> Result<bool, EnvelopeError> {
        Ok(revision == self.revision && frame == self.position()?.frame)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_fractional_frame_boundary() {
        let mut p = PreviewTransport::new(30000, 30000, 1001, 48000).unwrap();
        p.play(5000);
        let boundary = p.frame_start(10000).unwrap();
        assert_eq!(p.tick(5000 + boundary - 1).unwrap().frame, 9999);
        assert_eq!(p.tick(5000 + boundary).unwrap().frame, 10000);
        assert_eq!(p.tick(5000 + boundary).unwrap().sample, boundary);
    }
    #[test]
    fn pause_seek_resume_and_end() {
        let mut p = PreviewTransport::new(90, 30, 1, 48000).unwrap();
        p.play(10);
        assert_eq!(p.pause(16010).unwrap().frame, 10);
        assert_eq!(p.tick(99999).unwrap().frame, 10);
        assert_eq!(p.seek(50, 100000).unwrap().frame, 50);
        p.play(100000);
        assert_eq!(p.tick(101600).unwrap().frame, 51);
        let pos = p.tick(200000).unwrap();
        assert_eq!(pos.frame, 89);
        assert!(!pos.playing);
        assert_eq!(pos.sample, 144000);
        p.play(200000);
        assert_eq!(p.position().unwrap().frame, 0);
    }
    #[test]
    fn loop_and_device_reset_guard() {
        let mut p = PreviewTransport::new(30, 30, 1, 48000).unwrap();
        p.set_loop(true, 0).unwrap();
        p.play(100);
        assert_eq!(p.tick(48100 + 1600).unwrap().frame, 1);
        assert!(p.tick(500).is_err());
        p.seek(15, 0).unwrap();
        assert_eq!(p.tick(1600).unwrap().frame, 16);
    }
    #[test]
    fn stale_async_frames_rejected() {
        let mut p = PreviewTransport::new(90, 30, 1, 48000).unwrap();
        assert!(p.accepts_frame(0, 0).unwrap());
        p.invalidate().unwrap();
        assert!(!p.accepts_frame(0, 0).unwrap());
        assert!(p.accepts_frame(1, 0).unwrap());
        p.seek(5, 0).unwrap();
        assert!(!p.accepts_frame(1, 0).unwrap());
        assert!(p.accepts_frame(1, 5).unwrap());
        assert!(p.seek(91, 0).is_err());
    }
}

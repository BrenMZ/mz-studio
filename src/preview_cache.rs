//! Bounded preview frame cache with explicit source/edit identity and seek generation.
//! A transport caller owns the immutable source generation and increments it on content swap.
use crate::{preview_transport::PreviewTransport, EnvelopeError};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
type R<T> = Result<T, EnvelopeError>;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameKey {
    pub source_generation: u64,
    pub revision: u64,
    pub frame: u64,
    pub width: u32,
    pub height: u32,
}
impl FrameKey {
    pub fn rgb_bytes(self) -> R<usize> {
        if !(64..=1920).contains(&self.width)
            || !(64..=1920).contains(&self.height)
            || u64::from(self.width) * u64::from(self.height) > 1920 * 1080
        {
            return Err(EnvelopeError("Invalid preview dimensions"));
        }
        Ok(self.width as usize * self.height as usize * 3)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeRequest {
    pub key: FrameKey,
    pub generation: u64,
    pub count: u32,
}
#[derive(Debug)]
pub struct FrameCache {
    budget: usize,
    used: usize,
    frames: HashMap<FrameKey, Arc<[u8]>>,
    lru: VecDeque<FrameKey>,
}
impl FrameCache {
    pub fn new(budget: usize) -> R<Self> {
        if budget == 0 || budget > 128 * 1024 * 1024 {
            return Err(EnvelopeError("Preview budget bound"));
        }
        Ok(Self {
            budget,
            used: 0,
            frames: HashMap::new(),
            lru: VecDeque::new(),
        })
    }
    pub fn bytes(&self) -> usize {
        self.used
    }
    pub fn entries(&self) -> usize {
        self.frames.len()
    }
    pub fn clear(&mut self) {
        self.frames.clear();
        self.lru.clear();
        self.used = 0;
    }
    pub fn get(&mut self, key: FrameKey) -> Option<Arc<[u8]>> {
        let v = self.frames.get(&key)?.clone();
        self.lru.retain(|k| *k != key);
        self.lru.push_back(key);
        Some(v)
    }
    fn insert(&mut self, key: FrameKey, data: Arc<[u8]>) -> R<()> {
        if data.len() != key.rgb_bytes()? || data.len() > self.budget {
            return Err(EnvelopeError("Invalid cached frame or budget"));
        }
        if let Some(old) = self.frames.remove(&key) {
            self.used -= old.len();
            self.lru.retain(|k| *k != key);
        }
        while self.used + data.len() > self.budget || self.frames.len() >= 128 {
            let k = self
                .lru
                .pop_front()
                .ok_or(EnvelopeError("Cache accounting"))?;
            self.used -= self
                .frames
                .remove(&k)
                .ok_or(EnvelopeError("Cache accounting"))?
                .len();
        }
        self.used += data.len();
        self.lru.push_back(key);
        self.frames.insert(key, data);
        Ok(())
    }
}
pub struct PreviewCache {
    source_generation: u64,
    revision: u64,
    seek_generation: u64,
    width: u32,
    height: u32,
    total: u64,
    cache: FrameCache,
}
impl PreviewCache {
    pub fn new(
        source_generation: u64,
        revision: u64,
        width: u32,
        height: u32,
        total: u64,
        budget: usize,
    ) -> R<Self> {
        if total == 0 || total > 1800 {
            return Err(EnvelopeError("Preview frame bound"));
        }
        let k = FrameKey {
            source_generation,
            revision,
            frame: 0,
            width,
            height,
        };
        if k.rgb_bytes()? > budget {
            return Err(EnvelopeError("Frame exceeds cache budget"));
        }
        Ok(Self {
            source_generation,
            revision,
            seek_generation: 0,
            width,
            height,
            total,
            cache: FrameCache::new(budget)?,
        })
    }
    fn key(&self, frame: u64) -> FrameKey {
        FrameKey {
            source_generation: self.source_generation,
            revision: self.revision,
            frame,
            width: self.width,
            height: self.height,
        }
    }
    /// Begin a decode window for the current transport location.
    pub fn request(&mut self, p: &PreviewTransport, desired: u32) -> R<DecodeRequest> {
        let pos = p.position()?;
        if pos.revision != self.revision || pos.frame >= self.total || desired == 0 || desired > 16
        {
            return Err(EnvelopeError("Invalid preview request"));
        }
        self.seek_generation = self
            .seek_generation
            .checked_add(1)
            .ok_or(EnvelopeError("Preview generation overflow"))?;
        let key = self.key(pos.frame);
        let cap = (self.cache.budget / key.rgb_bytes()?) as u64;
        let count = u64::from(desired).min(self.total - pos.frame).min(cap) as u32;
        Ok(DecodeRequest {
            key,
            generation: self.seek_generation,
            count,
        })
    }
    /// A caller invokes cancel on seek before issuing a new request, or invalidate on edit.
    pub fn cancel(&mut self) -> R<()> {
        self.seek_generation = self
            .seek_generation
            .checked_add(1)
            .ok_or(EnvelopeError("Preview generation overflow"))?;
        Ok(())
    }
    pub fn invalidate(&mut self, source_generation: u64, revision: u64) -> R<()> {
        self.cancel()?;
        self.source_generation = source_generation;
        self.revision = revision;
        self.cache.clear();
        Ok(())
    }
    /// Window completion validates every byte and ordinal before publishing any frame.
    /// Old results cannot populate a new revision, replacement source, or seek generation.
    pub fn finish(&mut self, request: DecodeRequest, frames: Vec<Arc<[u8]>>) -> R<bool> {
        if request.generation != self.seek_generation || request.key != self.key(request.key.frame)
        {
            return Ok(false);
        }
        let size = request.key.rgb_bytes()?;
        if request.count == 0
            || request.count > 16
            || request
                .key
                .frame
                .checked_add(u64::from(request.count))
                .is_none_or(|n| n > self.total)
            || frames.len() != request.count as usize
            || frames.iter().any(|f| f.len() != size)
            || size * frames.len() > self.cache.budget
        {
            return Err(EnvelopeError("Incomplete or malformed preview window"));
        }
        for (i, data) in frames.into_iter().enumerate() {
            self.cache
                .insert(self.key(request.key.frame + i as u64), data)?;
        }
        Ok(true)
    }
    pub fn get(&mut self, p: &PreviewTransport) -> R<Option<Arc<[u8]>>> {
        let pos = p.position()?;
        if pos.revision != self.revision || pos.frame >= self.total {
            return Ok(None);
        }
        Ok(self.cache.get(self.key(pos.frame)))
    }
    pub fn bytes(&self) -> usize {
        self.cache.bytes()
    }
    pub fn entries(&self) -> usize {
        self.cache.entries()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn frame(n: u8) -> Arc<[u8]> {
        vec![n; 64 * 64 * 3].into()
    }
    #[test]
    fn cache_bounded_and_seek_hits() {
        let mut p = PreviewTransport::new(30, 30, 1, 48000).unwrap();
        let mut c = PreviewCache::new(1, 0, 64, 64, 30, 64 * 64 * 3 * 2).unwrap();
        let r = c.request(&p, 8).unwrap();
        assert_eq!(r.count, 2);
        assert!(c.finish(r, vec![frame(1), frame(2)]).unwrap());
        assert_eq!(c.get(&p).unwrap().unwrap()[0], 1);
        p.seek(1, 0).unwrap();
        assert_eq!(c.get(&p).unwrap().unwrap()[0], 2);
        p.seek(2, 0).unwrap();
        let r = c.request(&p, 8).unwrap();
        assert!(c.finish(r, vec![frame(3), frame(4)]).unwrap());
        assert_eq!(c.entries(), 2);
        assert_eq!(c.bytes(), 64 * 64 * 3 * 2);
        p.seek(0, 0).unwrap();
        assert!(c.get(&p).unwrap().is_none());
    }
    #[test]
    fn stale_source_revision_and_seek_windows() {
        let mut p = PreviewTransport::new(30, 30, 1, 48000).unwrap();
        let mut c = PreviewCache::new(1, 0, 64, 64, 30, 32768).unwrap();
        let r = c.request(&p, 2).unwrap();
        c.cancel().unwrap();
        p.seek(4, 0).unwrap();
        assert!(!c.finish(r, vec![frame(1), frame(2)]).unwrap());
        let r = c.request(&p, 2).unwrap();
        p.invalidate().unwrap();
        c.invalidate(2, 1).unwrap();
        assert!(!c.finish(r, vec![frame(1), frame(2)]).unwrap());
        assert!(c.get(&p).unwrap().is_none());
        let r = c.request(&p, 2).unwrap();
        assert!(c.finish(r, vec![frame(4), frame(5)]).unwrap());
        assert_eq!(c.get(&p).unwrap().unwrap()[0], 4);
    }
    #[test]
    fn rejects_incomplete_and_caps_final_window() {
        let mut p = PreviewTransport::new(30, 30, 1, 48000).unwrap();
        let mut c = PreviewCache::new(1, 0, 64, 64, 30, 32768).unwrap();
        p.seek(29, 0).unwrap();
        let r = c.request(&p, 16).unwrap();
        assert_eq!(r.count, 1);
        assert!(c.finish(r, vec![]).is_err());
        assert_eq!(c.entries(), 0);
        assert!(c.finish(r, vec![vec![0; 7].into()]).is_err());
        assert_eq!(c.entries(), 0);
        assert!(c.finish(r, vec![frame(8)]).unwrap());
    }
}

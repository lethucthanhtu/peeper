//! Frame hand-off between the decode thread and the UI: a fixed pool of tile buffers and a
//! latest-wins slot. Mirrors architecture §3, plus `recv_at`/`decoded_at` for latency.
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Fixed set of preallocated tile buffers. `get` never allocates.
pub struct BufPool {
    free: Mutex<Vec<Vec<u8>>>,
    buf_len: usize,
    capacity: usize,
}

impl BufPool {
    pub fn new(buf_len: usize, capacity: usize) -> Arc<BufPool> {
        let free = (0..capacity).map(|_| vec![0u8; buf_len]).collect();
        Arc::new(BufPool {
            free: Mutex::new(free),
            buf_len,
            capacity,
        })
    }

    /// `None` when every buffer is out.
    pub fn get(self: &Arc<Self>) -> Option<PooledBuf> {
        let v = self.free.lock().unwrap().pop()?;
        Some(PooledBuf {
            buf: Some(v),
            pool: Arc::clone(self),
        })
    }

    pub fn available(&self) -> usize {
        self.free.lock().unwrap().len()
    }

    pub fn buf_len(&self) -> usize {
        self.buf_len
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

/// A buffer on loan from a [`BufPool`]; returned on drop.
pub struct PooledBuf {
    buf: Option<Vec<u8>>,
    pool: Arc<BufPool>,
}

impl Deref for PooledBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.buf.as_deref().expect("buffer present until drop")
    }
}

impl DerefMut for PooledBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        self.buf.as_deref_mut().expect("buffer present until drop")
    }
}

impl Drop for PooledBuf {
    fn drop(&mut self) {
        if let Some(v) = self.buf.take()
            && let Ok(mut free) = self.pool.free.lock()
        {
            free.push(v);
        }
    }
}

/// One decoded, tile-sized BGRA frame.
pub struct DecodedFrame {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub data: PooledBuf,
    pub recv_at: Instant,
    pub decoded_at: Instant,
}

/// Latest-wins hand-off: a new frame replaces (and frees) an unshown one.
#[derive(Default)]
pub struct FrameSlot {
    slot: Mutex<Option<DecodedFrame>>,
}

impl FrameSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// `true` when an unshown frame was replaced.
    pub fn put(&self, f: DecodedFrame) -> bool {
        let old = self.slot.lock().unwrap().replace(f);
        // `old` drops here, outside the lock, returning its buffer to the pool.
        old.is_some()
    }

    pub fn take(&self) -> Option<DecodedFrame> {
        self.slot.lock().unwrap().take()
    }
}

pub type RepaintFn = Arc<dyn Fn() + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(seq: u64, data: PooledBuf) -> DecodedFrame {
        let now = Instant::now();
        DecodedFrame {
            seq,
            width: 2,
            height: 2,
            stride: 8,
            data,
            recv_at: now,
            decoded_at: now,
        }
    }

    #[test]
    fn pool_returns_buffer_on_drop() {
        let pool = BufPool::new(16, 2);
        let a = pool.get().unwrap();
        let _b = pool.get().unwrap();
        assert_eq!(pool.available(), 0);
        assert!(pool.get().is_none());
        drop(a);
        assert_eq!(pool.available(), 1);
    }

    #[test]
    fn pool_reuses_same_allocation() {
        let pool = BufPool::new(16, 2);
        let a = pool.get().unwrap();
        let p = a.as_ptr();
        assert_eq!(a.len(), 16);
        drop(a);
        let b = pool.get().unwrap();
        assert_eq!(b.as_ptr(), p);
    }

    #[test]
    fn slot_is_latest_wins() {
        let pool = BufPool::new(16, 2);
        let slot = FrameSlot::new();
        assert!(!slot.put(frame(1, pool.get().unwrap())));
        assert!(slot.put(frame(2, pool.get().unwrap())));
        assert_eq!(slot.take().unwrap().seq, 2);
        assert!(slot.take().is_none());
    }

    #[test]
    fn replaced_frame_returns_its_buffer() {
        let pool = BufPool::new(16, 2);
        let slot = FrameSlot::new();
        slot.put(frame(1, pool.get().unwrap()));
        slot.put(frame(2, pool.get().unwrap()));
        assert_eq!(pool.available(), 1);
    }

    #[test]
    fn single_buffer_pool_recovers_after_take() {
        let pool = BufPool::new(16, 1);
        let slot = FrameSlot::new();
        slot.put(frame(1, pool.get().unwrap()));
        assert!(pool.get().is_none());
        drop(slot.take());
        assert!(pool.get().is_some());
    }
}

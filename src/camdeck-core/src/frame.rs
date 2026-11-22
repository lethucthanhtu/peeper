//! Owner: T5. Decoded frame types passed from media to the UI.

use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard};

/// Lock a mutex, recovering the data if another thread panicked while holding it.
/// The guarded values here (buffers, one frame) stay valid after any panic.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Size of a tile in physical pixels; decoders scale to this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TileSize {
    pub w: u32,
    pub h: u32,
}

/// A small pool of reusable pixel buffers. It keeps at most `capacity` idle buffers;
/// extra buffers are freed on drop.
#[derive(Clone)]
pub struct BufPool {
    inner: Arc<PoolInner>,
}

struct PoolInner {
    capacity: usize,
    free: Mutex<Vec<Vec<u8>>>,
}

impl BufPool {
    /// `capacity_per_tile` is normally 2: one frame in the slot, one being written.
    pub fn new(capacity_per_tile: usize) -> Self {
        Self {
            inner: Arc::new(PoolInner {
                capacity: capacity_per_tile,
                free: Mutex::new(Vec::with_capacity(capacity_per_tile)),
            }),
        }
    }

    /// A buffer of exactly `len` bytes. Reuses an idle buffer when one exists;
    /// its contents are unspecified (the decoder overwrites every byte).
    pub fn get(&self, len: usize) -> PooledBuf {
        let mut buf = lock(&self.inner.free).pop().unwrap_or_default();
        buf.resize(len, 0);
        PooledBuf {
            buf,
            pool: Arc::clone(&self.inner),
        }
    }

    /// Number of idle buffers waiting for reuse.
    pub fn available(&self) -> usize {
        lock(&self.inner.free).len()
    }
}

impl fmt::Debug for BufPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BufPool")
            .field("capacity", &self.inner.capacity)
            .field("available", &self.available())
            .finish()
    }
}

/// A pixel buffer that returns to its [`BufPool`] on drop.
pub struct PooledBuf {
    buf: Vec<u8>,
    pool: Arc<PoolInner>,
}

impl Deref for PooledBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.buf
    }
}

impl DerefMut for PooledBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.buf
    }
}

impl Drop for PooledBuf {
    fn drop(&mut self) {
        let mut free = lock(&self.pool.free);
        if free.len() < self.pool.capacity {
            free.push(std::mem::take(&mut self.buf));
        }
    }
}

/// Never prints pixel bytes.
impl fmt::Debug for PooledBuf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PooledBuf")
            .field("len", &self.buf.len())
            .finish()
    }
}

/// Tile-sized BGRA pixels, owned by a pooled buffer that returns to its pool on drop.
#[derive(Debug)]
pub struct DecodedFrame {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    /// Bytes per row.
    pub stride: u32,
    pub data: PooledBuf,
}

/// Latest-wins single slot; the writer replaces an unshown frame.
#[derive(Debug, Default)]
pub struct FrameSlot {
    slot: Mutex<Option<DecodedFrame>>,
}

impl FrameSlot {
    pub fn put(&self, f: DecodedFrame) {
        let old = lock(&self.slot).replace(f);
        // Return the replaced frame's buffer outside the slot lock.
        drop(old);
    }

    pub fn take(&self) -> Option<DecodedFrame> {
        lock(&self.slot).take()
    }
}

/// Injected by the app (wraps `egui::Context::request_repaint`). Must be cheap and non-blocking.
pub type RepaintFn = Arc<dyn Fn() + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(pool: &BufPool, seq: u64) -> DecodedFrame {
        DecodedFrame {
            seq,
            width: 2,
            height: 2,
            stride: 8,
            data: pool.get(16),
        }
    }

    #[test]
    fn frame_slot_latest_wins_and_returns_buffer() {
        let pool = BufPool::new(2);
        let slot = FrameSlot::default();
        slot.put(frame(&pool, 1));
        slot.put(frame(&pool, 2));
        assert_eq!(pool.available(), 1); // frame 1's buffer came back
        assert_eq!(slot.take().unwrap().seq, 2);
        assert!(slot.take().is_none());
    }

    #[test]
    fn pool_never_exceeds_capacity() {
        let pool = BufPool::new(2);
        let bufs: Vec<_> = (0..3).map(|_| pool.get(64)).collect();
        assert_eq!(pool.available(), 0); // the third get allocated
        drop(bufs);
        assert_eq!(pool.available(), 2);
    }

    #[test]
    fn reused_buffer_has_requested_len_and_is_writable() {
        let pool = BufPool::new(1);
        drop(pool.get(64));
        let mut b = pool.get(16);
        assert_eq!(pool.available(), 0);
        assert_eq!(b.len(), 16);
        b[15] = 7;
        assert_eq!(b[15], 7);
    }
}

//! Bitmap physical frame allocator (4 KiB frames).

use alloc::vec;
use alloc::vec::Vec;

pub const FRAME_SIZE: usize = 4096;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum MemError {
    OutOfRange,
    DoubleFree,
}

pub struct FrameAllocator {
    bitmap: Vec<u64>,
    total: usize,
    free: usize,
    next: usize,
}

impl FrameAllocator {
    pub fn new(total_frames: usize) -> Self {
        let words = total_frames.div_ceil(64);
        let mut bitmap = vec![0u64; words];
        // Mark the padding bits of the last word as used so they are never handed out.
        let rem = total_frames % 64;
        if rem != 0 {
            bitmap[words - 1] = !0u64 << rem;
        }
        FrameAllocator {
            bitmap,
            total: total_frames,
            free: total_frames,
            next: 0,
        }
    }

    pub fn total(&self) -> usize {
        self.total
    }

    pub fn free_frames(&self) -> usize {
        self.free
    }

    pub fn used_frames(&self) -> usize {
        self.total - self.free
    }

    fn is_used(&self, i: usize) -> bool {
        self.bitmap[i / 64] & (1 << (i % 64)) != 0
    }

    fn set(&mut self, i: usize, used: bool) {
        if used {
            self.bitmap[i / 64] |= 1 << (i % 64);
        } else {
            self.bitmap[i / 64] &= !(1 << (i % 64));
        }
    }

    /// Allocate one frame (next-fit).
    pub fn alloc(&mut self) -> Option<usize> {
        if self.free == 0 {
            return None;
        }
        for k in 0..self.total {
            let i = (self.next + k) % self.total;
            if !self.is_used(i) {
                self.set(i, true);
                self.free -= 1;
                self.next = (i + 1) % self.total;
                return Some(i);
            }
        }
        None
    }

    /// Allocate `n` physically contiguous frames; returns the first index.
    pub fn alloc_contiguous(&mut self, n: usize) -> Option<usize> {
        if n == 0 || n > self.free {
            return None;
        }
        let mut run = 0;
        for i in 0..self.total {
            if self.is_used(i) {
                run = 0;
            } else {
                run += 1;
                if run == n {
                    let start = i + 1 - n;
                    for j in start..=i {
                        self.set(j, true);
                    }
                    self.free -= n;
                    return Some(start);
                }
            }
        }
        None
    }

    pub fn free(&mut self, i: usize) -> Result<(), MemError> {
        if i >= self.total {
            return Err(MemError::OutOfRange);
        }
        if !self.is_used(i) {
            return Err(MemError::DoubleFree);
        }
        self.set(i, false);
        self.free += 1;
        if i < self.next {
            self.next = i;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alloc_and_free() {
        let mut a = FrameAllocator::new(70);
        assert_eq!(a.free_frames(), 70);
        let f0 = a.alloc().unwrap();
        let f1 = a.alloc().unwrap();
        assert_ne!(f0, f1);
        assert_eq!(a.used_frames(), 2);
        a.free(f0).unwrap();
        assert_eq!(a.free(f0), Err(MemError::DoubleFree));
        assert_eq!(a.free(1000), Err(MemError::OutOfRange));
        assert_eq!(a.free_frames(), 69);
    }

    #[test]
    fn exhausts_exactly() {
        let mut a = FrameAllocator::new(70);
        let mut got = Vec::new();
        while let Some(f) = a.alloc() {
            assert!(f < 70);
            got.push(f);
        }
        assert_eq!(got.len(), 70);
        got.sort();
        got.dedup();
        assert_eq!(got.len(), 70);
        assert_eq!(a.alloc(), None);
    }

    #[test]
    fn contiguous() {
        let mut a = FrameAllocator::new(16);
        let s = a.alloc_contiguous(4).unwrap();
        assert_eq!(s, 0);
        let _ = a.alloc().unwrap(); // frame 4
        a.free(2).unwrap();
        // hole of 1 at index 2; next 4-run must start at 5
        assert_eq!(a.alloc_contiguous(4), Some(5));
        assert_eq!(a.alloc_contiguous(100), None);
    }
}

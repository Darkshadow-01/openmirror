// 20 ms Opus frame jitter buffer: reorders by sequence, waits for a small
// target depth before releasing audio, reports gaps (caller runs decoder PLC),
// and is hard-bounded so a hostile/bursty peer cannot grow memory or latency.

use std::collections::BTreeMap;

pub const AUDIO_FRAME_DURATION_MS: u32 = 20;
/// 60 ms prefill target: three 20 ms frames of jitter absorption.
pub const DEFAULT_TARGET_FRAMES: usize = 3;
/// Hard cap: 240 ms. Frames beyond this drop instead of growing latency.
pub const DEFAULT_MAX_FRAMES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JitterPush {
    Accepted,
    /// Sequence already played or skipped past.
    Late,
    /// Same sequence is already buffered.
    Duplicate,
    /// Buffer is full; the incoming frame was dropped.
    Overflow,
}

#[derive(Debug, PartialEq, Eq)]
pub enum JitterPop<T> {
    /// Next in-order decoded payload.
    Frame { seq: u64, payload: T },
    /// No payload for this sequence yet but later frames exist: conceal and
    /// advance past the gap.
    Missing { seq: u64 },
    /// Nothing buffered (and re-enter prefill before playing again).
    Underrun,
    /// Still filling to the target depth.
    Buffering,
}

#[derive(Clone, Debug)]
pub struct JitterBuffer<T> {
    max_frames: usize,
    target_frames: usize,
    next_seq: Option<u64>,
    primed: bool,
    frames: BTreeMap<u64, T>,
    dropped_late: u64,
    dropped_duplicate: u64,
    dropped_overflow: u64,
    underruns: u64,
}

impl<T> JitterBuffer<T> {
    pub fn new(max_frames: usize, target_frames: usize) -> Self {
        let max_frames = max_frames.max(1);
        let target_frames = target_frames.min(max_frames);
        Self {
            max_frames,
            target_frames,
            next_seq: None,
            primed: false,
            frames: BTreeMap::new(),
            dropped_late: 0,
            dropped_duplicate: 0,
            dropped_overflow: 0,
            underruns: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn next_seq(&self) -> Option<u64> {
        self.next_seq
    }

    pub fn is_primed(&self) -> bool {
        self.primed
    }

    pub fn dropped_late(&self) -> u64 {
        self.dropped_late
    }

    pub fn dropped_duplicate(&self) -> u64 {
        self.dropped_duplicate
    }

    pub fn dropped_overflow(&self) -> u64 {
        self.dropped_overflow
    }

    pub fn underruns(&self) -> u64 {
        self.underruns
    }

    pub fn push(&mut self, seq: u64, payload: T) -> JitterPush {
        if let Some(next) = self.next_seq {
            if seq < next {
                self.dropped_late += 1;
                return JitterPush::Late;
            }
        }
        if self.frames.contains_key(&seq) {
            self.dropped_duplicate += 1;
            return JitterPush::Duplicate;
        }
        if self.frames.len() >= self.max_frames {
            // Full: keep the nearest-term frames. Drop the highest future
            // frame if the incoming one is earlier; otherwise drop incoming.
            if let Some((&highest, _)) = self.frames.iter().next_back() {
                if seq >= highest {
                    self.dropped_overflow += 1;
                    return JitterPush::Overflow;
                }
                self.frames.remove(&highest);
                self.dropped_overflow += 1;
            }
        }
        if self.next_seq.is_none() {
            self.next_seq = Some(seq);
            self.primed = self.target_frames == 0;
        }
        self.frames.insert(seq, payload);
        JitterPush::Accepted
    }

    pub fn pop(&mut self) -> JitterPop<T> {
        if !self.primed {
            if self.frames.len() < self.target_frames {
                return JitterPop::Buffering;
            }
            self.primed = true;
        }
        let Some(next) = self.next_seq else {
            self.primed = false;
            self.underruns += 1;
            return JitterPop::Underrun;
        };
        if let Some(payload) = self.frames.remove(&next) {
            self.next_seq = Some(next + 1);
            return JitterPop::Frame { seq: next, payload };
        }
        if self.frames.is_empty() {
            self.next_seq = None;
            self.primed = false;
            self.underruns += 1;
            return JitterPop::Underrun;
        }
        // Later frames are waiting: report the gap so the caller can run PLC.
        self.next_seq = Some(next + 1);
        JitterPop::Missing { seq: next }
    }
}

impl<T> Default for JitterBuffer<T> {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_FRAMES, DEFAULT_TARGET_FRAMES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(n: u64) -> Vec<u8> {
        vec![n as u8]
    }

    #[test]
    fn waits_for_target_then_returns_frames_in_order() {
        let mut jb = JitterBuffer::new(8, 3);
        assert_eq!(jb.pop(), JitterPop::Buffering);
        assert_eq!(jb.push(0, payload(0)), JitterPush::Accepted);
        assert_eq!(jb.push(2, payload(2)), JitterPush::Accepted);
        assert_eq!(jb.push(1, payload(1)), JitterPush::Accepted);
        assert_eq!(
            jb.pop(),
            JitterPop::Frame {
                seq: 0,
                payload: payload(0)
            }
        );
        assert_eq!(
            jb.pop(),
            JitterPop::Frame {
                seq: 1,
                payload: payload(1)
            }
        );
        assert_eq!(
            jb.pop(),
            JitterPop::Frame {
                seq: 2,
                payload: payload(2)
            }
        );
        assert_eq!(jb.pop(), JitterPop::Underrun);
    }

    #[test]
    fn late_and_duplicate_frames_are_dropped() {
        let mut jb = JitterBuffer::new(8, 1);
        assert_eq!(jb.push(3, payload(3)), JitterPush::Accepted);
        assert_eq!(jb.push(3, payload(3)), JitterPush::Duplicate);
        assert_eq!(
            jb.pop(),
            JitterPop::Frame {
                seq: 3,
                payload: payload(3)
            }
        );
        // next_seq is now 4; anything before it is late.
        assert_eq!(jb.push(2, payload(2)), JitterPush::Late);
        assert_eq!(jb.push(3, payload(3)), JitterPush::Late);
        assert_eq!(jb.dropped_duplicate(), 1);
        assert_eq!(jb.dropped_late(), 2);
    }

    #[test]
    fn gap_reports_missing_and_advances_without_blocking_later_frames() {
        let mut jb = JitterBuffer::new(8, 1);
        jb.push(10, payload(10));
        jb.push(12, payload(12));
        assert_eq!(
            jb.pop(),
            JitterPop::Frame {
                seq: 10,
                payload: payload(10)
            }
        );
        assert_eq!(jb.pop(), JitterPop::Missing { seq: 11 });
        assert_eq!(
            jb.pop(),
            JitterPop::Frame {
                seq: 12,
                payload: payload(12)
            }
        );
        // Late fill for the gap after it was skipped is rejected.
        assert_eq!(jb.push(11, payload(11)), JitterPush::Late);
    }

    #[test]
    fn buffer_is_bounded_and_prefers_near_term_frames() {
        let mut jb = JitterBuffer::new(3, 1);
        for seq in [5, 6, 8] {
            assert_eq!(jb.push(seq, payload(seq)), JitterPush::Accepted);
        }
        assert_eq!(jb.len(), 3);
        // Newer than everything buffered: incoming dropped.
        assert_eq!(jb.push(9, payload(9)), JitterPush::Overflow);
        assert_eq!(jb.len(), 3);
        // Earlier than highest future frame: evicts highest (8), inserts 7.
        assert_eq!(jb.push(7, payload(7)), JitterPush::Accepted);
        assert_eq!(jb.dropped_overflow(), 2);
        assert_eq!(jb.len(), 3);
        let got: Vec<u64> = (0..3)
            .map(|_| match jb.pop() {
                JitterPop::Frame { seq, .. } => seq,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(got, vec![5, 6, 7]);
    }

    #[test]
    fn underrun_reenters_prefill_and_accepts_a_new_base_sequence() {
        let mut jb = JitterBuffer::new(8, 2);
        jb.push(0, payload(0));
        jb.push(1, payload(1));
        assert!(matches!(jb.pop(), JitterPop::Frame { seq: 0, .. }));
        assert!(matches!(jb.pop(), JitterPop::Frame { seq: 1, .. }));
        assert_eq!(jb.pop(), JitterPop::Underrun);
        assert_eq!(jb.underruns(), 1);
        assert!(!jb.is_primed());

        jb.push(50, payload(50));
        assert_eq!(jb.pop(), JitterPop::Buffering);
        jb.push(51, payload(51));
        assert_eq!(
            jb.pop(),
            JitterPop::Frame {
                seq: 50,
                payload: payload(50)
            }
        );
    }

    #[test]
    fn zero_target_releases_immediately() {
        let mut jb = JitterBuffer::<Vec<u8>>::new(4, 0);
        assert_eq!(jb.pop(), JitterPop::Underrun);
        jb.push(0, payload(0));
        assert_eq!(
            jb.pop(),
            JitterPop::Frame {
                seq: 0,
                payload: payload(0)
            }
        );
    }
}

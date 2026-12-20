use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

#[derive(Clone, Debug)]
pub struct DecodedFrame {
    /// Presentation timestamp — consumed by the ffmpeg feed path (dropped-frame
    /// logging); unreachable in default (non-ffmpeg) builds.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub pts: u64,
    pub width: u32,
    pub height: u32,
    pub nv12_data: Arc<Vec<u8>>,
    pub is_keyframe: bool,
}

pub struct FrameQueue {
    inner: Mutex<VecDeque<DecodedFrame>>,
    /// Newest decoded frame independent of queue drain — screenshot() must
    /// capture a static screen even when no new frame arrives for seconds.
    latest: Mutex<Option<DecodedFrame>>,
    /// Overflow bound read by `push` — ffmpeg builds only (see above).
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    capacity: usize,
    notify: watch::Sender<usize>,
}

impl FrameQueue {
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(VecDeque::with_capacity(capacity)),
            latest: Mutex::new(None),
            capacity,
            notify: watch::channel(0).0,
        }
    }

    /// Wait for a frame to be available.
    pub async fn wait_for_frame(&self) {
        let mut rx = self.notify.subscribe();
        let _ = rx.changed().await;
    }

    /// Enqueue a frame, returning the one dropped on overflow. Called from
    /// `feed_nal` in the ffmpeg pipeline only — not reachable in default builds.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn push(&self, frame: DecodedFrame) -> Option<DecodedFrame> {
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame.clone());
        let mut q = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let dropped = if q.len() >= self.capacity {
            q.pop_front()
        } else {
            None
        };
        q.push_back(frame);
        let _ = self.notify.send(q.len());
        dropped
    }

    pub fn pop_latest(&self) -> Option<DecodedFrame> {
        let mut q = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        // Drain all but the newest frame
        let latest = q.pop_back();
        q.clear();
        latest
    }

    /// Drop all queued and retained frames and wake waiters with an empty queue.
    pub fn clear(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clear();
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let _ = self.notify.send(0);
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Newest frame without draining — used by `screenshot` in ffmpeg builds
    /// only; not reachable in default builds.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn peek_latest(&self) -> Option<DecodedFrame> {
        self.latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_frame(pts: u64) -> DecodedFrame {
        DecodedFrame {
            pts,
            width: 1920,
            height: 1080,
            nv12_data: Arc::new(vec![0u8; 1920 * 1080 * 3 / 2]),
            is_keyframe: pts == 0,
        }
    }

    #[test]
    fn test_push_and_pop() {
        let q = FrameQueue::new(4);
        q.push(dummy_frame(1));
        q.push(dummy_frame(2));
        assert_eq!(q.len(), 2);
        let latest = q.pop_latest().unwrap();
        assert_eq!(latest.pts, 2);
        assert_eq!(q.len(), 0);
    }

    #[test]
    fn test_drop_oldest_on_overflow() {
        let q = FrameQueue::new(2);
        q.push(dummy_frame(1));
        q.push(dummy_frame(2));
        let dropped = q.push(dummy_frame(3));
        assert!(dropped.is_some());
        assert_eq!(dropped.unwrap().pts, 1);
        assert_eq!(q.len(), 2);
        let latest = q.pop_latest().unwrap();
        assert_eq!(latest.pts, 3);
    }

    #[test]
    fn test_pop_empty() {
        let q: FrameQueue = FrameQueue::new(4);
        assert!(q.pop_latest().is_none());
    }

    #[test]
    fn test_screenshot_frame_survives_queue_drain() {
        let q = FrameQueue::new(4);
        q.push(dummy_frame(1));
        assert_eq!(q.pop_latest().unwrap().pts, 1);
        assert_eq!(q.len(), 0);
        // A static screen stops producing frames; screenshot() still needs one.
        assert_eq!(q.peek_latest().expect("latest frame retained").pts, 1);
    }

    #[test]
    fn test_clear_drops_queued_and_latest_frames() {
        let q = FrameQueue::new(4);
        q.push(dummy_frame(1));
        assert_eq!(q.pop_latest().unwrap().pts, 1);
        q.push(dummy_frame(2));
        q.clear();
        assert!(q.peek_latest().is_none());
        assert_eq!(q.len(), 0);
    }

    #[test]
    fn clear_notifies_waiters() {
        let q = FrameQueue::new(4);
        q.push(dummy_frame(1));
        let rx = q.notify.subscribe();
        q.clear();
        assert!(rx.has_changed().unwrap());
        assert_eq!(*rx.borrow(), 0);
    }
}

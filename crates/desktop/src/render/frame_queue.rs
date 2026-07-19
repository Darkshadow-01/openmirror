use std::collections::VecDeque;
use std::sync::Mutex;
use tokio::sync::Notify;

#[derive(Clone, Debug)]
pub struct DecodedFrame {
    pub pts: u64,
    pub width: u32,
    pub height: u32,
    pub nv12_data: Vec<u8>,
    pub is_keyframe: bool,
}

pub struct FrameQueue {
    inner: Mutex<VecDeque<DecodedFrame>>,
    capacity: usize,
    notify: Notify,
}

impl FrameQueue {
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(VecDeque::with_capacity(capacity)),
            capacity,
            notify: Notify::new(),
        }
    }

    /// Wait for a frame to be available.
    pub async fn wait_for_frame(&self) {
        self.notify.notified().await;
    }

    pub fn push(&self, frame: DecodedFrame) -> Option<DecodedFrame> {
        let mut q = self.inner.lock().unwrap();
        let dropped = if q.len() >= self.capacity {
            q.pop_front()
        } else {
            None
        };
        q.push_back(frame);
        self.notify.notify_waiters();
        dropped
    }

    pub fn pop_latest(&self) -> Option<DecodedFrame> {
        let mut q = self.inner.lock().unwrap();
        // Drain all but the newest frame
        let latest = q.pop_back();
        q.clear();
        latest
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn peek_latest(&self) -> Option<DecodedFrame> {
        let q = self.inner.lock().unwrap();
        q.back().cloned()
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
            nv12_data: vec![0u8; 1920 * 1080 * 3 / 2],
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
        assert!(q.is_empty());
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
}

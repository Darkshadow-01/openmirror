// Closed-loop adaptive bitrate controller (1–25 Mbps, PHASE_2 §3.3).
//
// Turns decode/queue/RTT telemetry into a target bitrate sent to the device
// as `AbrFeedback`: immediate multiplicative decrease on congestion,
// two-sample healthy streak before a bounded additive/multiplicative increase.
// The user's LAN bitrate ceiling caps every step.

use crate::protocol::continuity::{
    ABR_MAX_BITRATE_KBPS, ABR_MAX_DECODE_P50_US, ABR_MAX_RTT_US, ABR_MIN_BITRATE_KBPS,
};

pub const ABR_START_KBPS: u32 = 16_000;
pub const ABR_MIN_STEP_KBPS: u32 = 250;
/// RTT at or below this is healthy; above the congested threshold we back off.
pub const ABR_RTT_HEALTHY_US: u32 = 80_000;
pub const ABR_RTT_CONGESTED_US: u32 = 200_000;
/// Decode time per 20 ms frame (5 ms healthy / 10 ms congested).
pub const ABR_DECODE_HEALTHY_US: u32 = 5_000;
pub const ABR_DECODE_CONGESTED_US: u32 = 10_000;
/// Queue depth in 20 ms frames.
pub const ABR_QUEUE_HEALTHY_FRAMES: u32 = 2;
pub const ABR_QUEUE_CONGESTED_FRAMES: u32 = 5;
pub const ABR_INCREASE_STREAK: u8 = 2;

#[derive(Clone, Debug)]
pub struct AbrController {
    target_kbps: u32,
    max_kbps: u32,
    healthy_streak: u8,
}

impl AbrController {
    pub fn new(max_kbps: u32) -> Self {
        let max_kbps = max_kbps.clamp(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS);
        Self {
            target_kbps: ABR_START_KBPS.min(max_kbps),
            max_kbps,
            healthy_streak: 0,
        }
    }

    pub fn target_kbps(&self) -> u32 {
        self.target_kbps
    }

    pub fn max_kbps(&self) -> u32 {
        self.max_kbps
    }

    /// Update the user's ceiling; an active target above it is clamped down.
    pub fn set_max_kbps(&mut self, max_kbps: u32) {
        self.max_kbps = max_kbps.clamp(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS);
        self.target_kbps = self.target_kbps.min(self.max_kbps);
        self.healthy_streak = 0;
    }

    /// Feed one telemetry sample and return the new clamped target bitrate.
    pub fn feedback(&mut self, rtt_us: u32, decode_p50_us: u32, queue_frames: u32) -> u32 {
        let rtt_us = rtt_us.min(ABR_MAX_RTT_US);
        let decode_p50_us = decode_p50_us.min(ABR_MAX_DECODE_P50_US);
        let congested = rtt_us > ABR_RTT_CONGESTED_US
            || decode_p50_us > ABR_DECODE_CONGESTED_US
            || queue_frames > ABR_QUEUE_CONGESTED_FRAMES;
        let healthy = rtt_us <= ABR_RTT_HEALTHY_US
            && decode_p50_us <= ABR_DECODE_HEALTHY_US
            && queue_frames <= ABR_QUEUE_HEALTHY_FRAMES;

        if congested {
            self.healthy_streak = 0;
            let severe = decode_p50_us > ABR_DECODE_CONGESTED_US.saturating_mul(2)
                || queue_frames >= ABR_QUEUE_CONGESTED_FRAMES * 2
                || rtt_us > ABR_RTT_CONGESTED_US.saturating_mul(2);
            let reduced = if severe {
                self.target_kbps / 2
            } else {
                (self.target_kbps as u64 * 3 / 4) as u32
            };
            self.target_kbps = reduced.clamp(ABR_MIN_BITRATE_KBPS, self.max_kbps);
        } else if healthy {
            if self.target_kbps < self.max_kbps {
                self.healthy_streak = self.healthy_streak.saturating_add(1);
                if self.healthy_streak >= ABR_INCREASE_STREAK {
                    self.healthy_streak = 0;
                    let step = (self.target_kbps / 10).max(ABR_MIN_STEP_KBPS);
                    self.target_kbps = self.target_kbps.saturating_add(step).min(self.max_kbps);
                }
            } else {
                self.healthy_streak = 0;
            }
        } else {
            self.healthy_streak = 0;
        }
        self.target_kbps
            .clamp(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_below_ceiling_and_stays_within_1_to_25_mbps() {
        let mut abr = AbrController::new(25_000);
        assert_eq!(abr.target_kbps(), ABR_START_KBPS);
        // Healthy samples climb but never exceed the 25 Mbps wire maximum.
        for _ in 0..200 {
            abr.feedback(10_000, 1_000, 0);
        }
        assert_eq!(abr.target_kbps(), 25_000);

        // Congestion repeated drops all the way to the 1 Mbps floor.
        for _ in 0..200 {
            abr.feedback(ABR_MAX_RTT_US, ABR_MAX_DECODE_P50_US, 50);
        }
        assert_eq!(abr.target_kbps(), ABR_MIN_BITRATE_KBPS);
    }

    #[test]
    fn congestion_from_any_signal_reduces_immediately() {
        for (rtt, decode, queue) in [
            (ABR_RTT_CONGESTED_US + 1, 1_000, 0),
            (10_000, ABR_DECODE_CONGESTED_US + 1, 0),
            (10_000, 1_000, ABR_QUEUE_CONGESTED_FRAMES + 1),
        ] {
            let mut abr = AbrController::new(25_000);
            let before = abr.target_kbps();
            let after = abr.feedback(rtt, decode, queue);
            assert!(
                after < before,
                "expected decrease for ({rtt}, {decode}, {queue})"
            );
            assert_eq!(after, before * 3 / 4);
            assert!((ABR_MIN_BITRATE_KBPS..=ABR_MAX_BITRATE_KBPS).contains(&after));
        }
    }

    #[test]
    fn severe_congestion_halves_and_is_clamped_to_floor() {
        let mut abr = AbrController::new(25_000);
        let before = abr.target_kbps();
        let after = abr.feedback(10_000, ABR_DECODE_CONGESTED_US * 2 + 1, 0);
        assert_eq!(after, before / 2);

        let mut low = AbrController::new(25_000);
        low.set_max_kbps(1_000);
        assert_eq!(
            low.feedback(ABR_MAX_RTT_US, ABR_MAX_DECODE_P50_US, 50),
            1_000
        );
    }

    #[test]
    fn healthy_samples_need_a_streak_before_increasing() {
        let mut abr = AbrController::new(25_000);
        let start = abr.target_kbps();
        assert_eq!(
            abr.feedback(10_000, 1_000, 1),
            start,
            "first healthy sample holds"
        );
        let increased = abr.feedback(10_000, 1_000, 1);
        assert!(increased > start);
        assert_eq!(increased, start + (start / 10).max(ABR_MIN_STEP_KBPS));

        // Neutral samples hold and reset the healthy streak.
        let held = abr.feedback(10_000, 1_000, ABR_QUEUE_HEALTHY_FRAMES + 1);
        assert_eq!(held, increased);
        assert_eq!(abr.feedback(10_000, 1_000, 1), increased);
    }

    #[test]
    fn ceiling_caps_target_and_new_ceiling_clamps_current() {
        let mut abr = AbrController::new(8_000);
        assert_eq!(abr.target_kbps(), 8_000);
        for _ in 0..10 {
            abr.feedback(10_000, 1_000, 0);
        }
        assert_eq!(abr.target_kbps(), 8_000);

        abr.set_max_kbps(4_000);
        assert_eq!(abr.target_kbps(), 4_000);
        assert_eq!(abr.max_kbps(), 4_000);

        abr.set_max_kbps(999_999);
        assert_eq!(abr.max_kbps(), ABR_MAX_BITRATE_KBPS);
        abr.set_max_kbps(0);
        assert_eq!(abr.max_kbps(), ABR_MIN_BITRATE_KBPS);
        assert_eq!(abr.target_kbps(), ABR_MIN_BITRATE_KBPS);
    }

    #[test]
    fn out_of_range_telemetry_is_clamped_before_decision() {
        let mut abr = AbrController::new(25_000);
        let start = abr.target_kbps();
        // u32::MAX RTT is clamped to the protocol max (severe congestion).
        let after = abr.feedback(u32::MAX, 0, 0);
        assert_eq!(after, start / 2);
    }
}

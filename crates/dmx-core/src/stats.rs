//! Frame timing statistics, shared by inputs (measured) and outputs (achieved).

use std::collections::VecDeque;
use std::time::Instant;

use serde::Serialize;

/// How many recent frame periods are kept for the "current" figures.
const WINDOW: usize = 256;
/// Span of recent periods used for the current rate and jitter, in ms.
const CURRENT_SPAN_MS: f32 = 1000.0;

#[derive(Debug, Default)]
pub struct FrameStats {
    frames: u64,
    first: Option<Instant>,
    last: Option<Instant>,
    periods_ms: VecDeque<f32>,
    min_ms: Option<f32>,
    max_ms: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RateSnapshot {
    pub frames: u64,
    /// Rate over roughly the last second.
    pub fps: f32,
    /// Rate since the first frame (or the last reset).
    pub fps_avg: f32,
    pub period_ms: Option<f32>,
    pub period_min_ms: Option<f32>,
    pub period_max_ms: Option<f32>,
    /// Standard deviation of the period over roughly the last second.
    pub jitter_ms: Option<f32>,
    pub last_frame_age_ms: Option<f32>,
}

impl FrameStats {
    pub fn record(&mut self, at: Instant) {
        if let Some(last) = self.last {
            let period = at.saturating_duration_since(last).as_secs_f32() * 1000.0;
            if self.periods_ms.len() == WINDOW {
                self.periods_ms.pop_front();
            }
            self.periods_ms.push_back(period);
            self.min_ms = Some(self.min_ms.map_or(period, |m| m.min(period)));
            self.max_ms = Some(self.max_ms.map_or(period, |m| m.max(period)));
        } else {
            self.first = Some(at);
        }
        self.last = Some(at);
        self.frames += 1;
    }

    pub fn reset(&mut self) {
        *self = FrameStats::default();
    }

    pub fn last(&self) -> Option<Instant> {
        self.last
    }

    pub fn snapshot(&self, now: Instant) -> RateSnapshot {
        let age_ms = self
            .last
            .map(|l| now.saturating_duration_since(l).as_secs_f32() * 1000.0);

        // Most recent periods covering about one second.
        let mut recent: Vec<f32> = Vec::new();
        let mut span = 0.0;
        for &p in self.periods_ms.iter().rev() {
            recent.push(p);
            span += p;
            if span >= CURRENT_SPAN_MS {
                break;
            }
        }

        let stale = age_ms.is_some_and(|a| a > CURRENT_SPAN_MS.max(2.0 * span));
        let (fps, jitter_ms) = if recent.is_empty() || span <= 0.0 || stale {
            (0.0, None)
        } else {
            let n = recent.len() as f32;
            let mean = span / n;
            let var = recent.iter().map(|p| (p - mean).powi(2)).sum::<f32>() / n;
            (1000.0 * n / span, Some(var.sqrt()))
        };

        let fps_avg = match (self.first, self.last) {
            (Some(first), Some(last)) if self.frames > 1 => {
                let secs = last.saturating_duration_since(first).as_secs_f32();
                if secs > 0.0 {
                    (self.frames - 1) as f32 / secs
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };

        RateSnapshot {
            frames: self.frames,
            fps,
            fps_avg,
            period_ms: self.periods_ms.back().copied(),
            period_min_ms: self.min_ms,
            period_max_ms: self.max_ms,
            jitter_ms,
            last_frame_age_ms: age_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn steady_rate_is_measured() {
        let mut stats = FrameStats::default();
        let start = Instant::now();
        for i in 0..100u32 {
            stats.record(start + Duration::from_millis(25) * i);
        }
        let snap = stats.snapshot(start + Duration::from_millis(25 * 99));
        assert_eq!(snap.frames, 100);
        assert!((snap.fps - 40.0).abs() < 0.1, "fps {}", snap.fps);
        assert!((snap.fps_avg - 40.0).abs() < 0.1);
        assert!(snap.jitter_ms.unwrap() < 0.01);
        assert!((snap.period_min_ms.unwrap() - 25.0).abs() < 0.01);
    }

    #[test]
    fn rate_drops_to_zero_when_signal_stops() {
        let mut stats = FrameStats::default();
        let start = Instant::now();
        for i in 0..50u32 {
            stats.record(start + Duration::from_millis(25) * i);
        }
        let snap = stats.snapshot(start + Duration::from_secs(10));
        assert_eq!(snap.fps, 0.0);
        assert!(snap.last_frame_age_ms.unwrap() > 8000.0);
    }
}

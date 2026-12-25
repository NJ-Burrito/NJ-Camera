//! The one clock: wall time minus pauses, and the placing of sound and picture on it.

use std::time::{Duration, Instant};

use crate::mux::AUDIO_RATE;

pub struct Clock {
    start: Instant,
    pauses: Vec<(Instant, Option<Instant>)>,
}

impl Clock {
    pub fn new(start: Instant) -> Self {
        Self {
            start,
            pauses: Vec::new(),
        }
    }

    pub fn pause(&mut self, at: Instant) {
        if !matches!(self.pauses.last(), Some((_, None))) {
            self.pauses.push((at, None));
        }
    }

    pub fn resume(&mut self, at: Instant) {
        if let Some((_, end @ None)) = self.pauses.last_mut() {
            *end = Some(at);
        }
    }

    /// Media time of a wall-clock moment; `None` before the start or inside a pause.
    pub fn media(&self, at: Instant) -> Option<Duration> {
        if at < self.start
            || self
                .pauses
                .iter()
                .any(|&(a, b)| at >= a && b.is_none_or(|b| at < b))
        {
            return None;
        }
        Some(self.upto(at))
    }

    /// Media time recorded up to `at`; stands still during a pause.
    pub fn upto(&self, at: Instant) -> Duration {
        let paused: Duration = self
            .pauses
            .iter()
            .map(|&(a, b)| b.unwrap_or(at).min(at).saturating_duration_since(a))
            .sum();
        at.saturating_duration_since(self.start)
            .saturating_sub(paused)
    }
}

pub fn frames_at(time: Duration) -> i64 {
    (time.as_nanos() * u128::from(AUDIO_RATE) / 1_000_000_000) as i64
}

/// What to do with a sound packet so that sample count and clock stay together.
#[derive(Debug, PartialEq)]
pub struct Placement {
    pub silence: u64,
    pub skip: usize,
    /// Repeat the first sample frame once: the device clock runs slow.
    pub stretch: bool,
}

/// `written`: sample frames in the file. `position`: where the clock puts this packet.
pub fn place(written: u64, position: i64, len: usize) -> Placement {
    const SMALL: i64 = AUDIO_RATE as i64 / 200; // 5 ms
    const LARGE: i64 = AUDIO_RATE as i64 / 50; // 20 ms: drift never gets this far, a hiccup does
    let error = position - written as i64;
    let mut p = Placement {
        silence: 0,
        skip: 0,
        stretch: false,
    };
    if error > LARGE {
        p.silence = error as u64;
    } else if error < -LARGE {
        p.skip = (-error as u64).min(len as u64) as usize;
    } else if error > SMALL {
        p.stretch = true;
    } else if error < -SMALL {
        p.skip = 1.min(len);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_leaves_no_gap() {
        let t = Instant::now();
        let s = |n| t + Duration::from_secs(n);
        let mut c = Clock::new(t);
        c.pause(s(2));
        assert_eq!(c.media(s(3)), None);
        assert_eq!(c.upto(s(4)), Duration::from_secs(2));
        c.resume(s(7));
        assert_eq!(c.media(s(1)), Some(Duration::from_secs(1)));
        assert_eq!(c.media(s(8)), Some(Duration::from_secs(3)));
    }

    #[test]
    fn a_drifting_device_stays_within_10_ms_over_10_minutes() {
        for ppm in [-1000.0_f64, -300.0, 300.0, 1000.0] {
            let mut written = 0u64;
            let mut device = 0u64; // samples the device delivered
            while device < 600 * 48_000 {
                // wall position of a sample from a device running `ppm` fast
                let position = (device as f64 / (1.0 + ppm / 1e6)) as i64;
                let p = place(written, position, 480);
                written += p.silence + 480 - p.skip as u64 + u64::from(p.stretch);
                device += 480;
                assert!(
                    (written as i64 - position - 480).abs() < 480,
                    "{ppm}: {written} {position}"
                );
            }
        }
    }

    #[test]
    fn a_hole_is_filled_with_silence() {
        // 80 ms behind after a hiccup: put right at once, not over half a minute
        assert_eq!(place(48_000, 44_160, 480).skip, 480);
        assert_eq!(place(48_000, 96_000, 480).silence, 48_000);
        assert_eq!(place(96_000, 48_000, 480).skip, 480);
    }
}

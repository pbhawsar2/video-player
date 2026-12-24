//! Pure playback domain helpers: time formatting, speed snapping, and UI scale clamping.

pub const DEFAULT_UI_SCALE: f64 = 1.20;
pub const SPEED_PRESETS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

pub fn clamp_scale(s: f64) -> f64 {
    if !s.is_finite() {
        return DEFAULT_UI_SCALE;
    }
    s.clamp(0.85, 2.00)
}

pub fn snap_speed(rate: f64) -> f64 {
    if !rate.is_finite() {
        return 1.0;
    }
    SPEED_PRESETS
        .iter()
        .copied()
        .min_by(|a, b| (a - rate).abs().total_cmp(&(b - rate).abs()))
        .unwrap_or(1.0)
}

pub fn speed_label(rate: f64) -> String {
    if (rate - rate.round()).abs() < 0.01 {
        format!("{}x", rate as i32)
    } else {
        format!("{rate}x")
    }
}

pub fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let r = s % 60;
    if h > 0 {
        format!("{h}:{m:02}:{r:02}")
    } else {
        format!("{m:02}:{r:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_time_cleanly() {
        assert_eq!(fmt_time(0.0), "00:00");
        assert_eq!(fmt_time(65.9), "01:05");
        assert_eq!(fmt_time(3661.0), "1:01:01");
    }

    #[test]
    fn scale_and_speed_clamping() {
        assert!((clamp_scale(0.20) - 0.85).abs() < 1e-9);
        assert!((clamp_scale(1.20) - 1.20).abs() < 1e-9);
        assert!((clamp_scale(4.50) - 2.00).abs() < 1e-9);
        assert!((clamp_scale(f64::NAN) - DEFAULT_UI_SCALE).abs() < 1e-9);

        assert!((snap_speed(0.5) - 0.5).abs() < 1e-9);
        assert!((snap_speed(1.20) - 1.25).abs() < 1e-9);
        assert!((snap_speed(1.48) - 1.5).abs() < 1e-9);
        assert!((snap_speed(2.8) - 2.0).abs() < 1e-9);
        assert!((snap_speed(f64::NAN) - 1.0).abs() < 1e-9);
        assert_eq!(speed_label(1.0), "1x");
        assert_eq!(speed_label(1.25), "1.25x");
    }
}

/// Convert a seek to a finite timestamp representable by GstClockTime.
pub fn seek_target(seconds: f64, duration: f64) -> Option<f64> {
    if !seconds.is_finite() {
        return None;
    }
    let limit = if duration.is_finite() && duration > 0.0 {
        duration
    } else {
        f64::MAX
    };
    Some(seconds.clamp(0.0, limit.min((u64::MAX / 1_000_000_000) as f64)))
}

#[derive(Default)]
pub struct PlayQueue {
    items: Vec<String>,
    index: usize,
}

impl PlayQueue {
    pub fn replace(&mut self, items: Vec<String>) {
        self.items = items;
        self.index = 0;
    }
    pub fn current(&self) -> Option<&str> {
        self.items.get(self.index).map(String::as_str)
    }
    pub fn position(&self) -> (usize, usize) {
        ((self.index + 1).min(self.items.len()), self.items.len())
    }
    pub fn step(&mut self, by: isize) -> Option<String> {
        let next = self.index.checked_add_signed(by)?;
        let item = self.items.get(next)?.clone();
        self.index = next;
        Some(item)
    }
}

#[test]
fn seeks_are_bounded_even_without_a_duration() {
    assert_eq!(seek_target(-4., 60.), Some(0.));
    assert_eq!(seek_target(65., 60.), Some(60.));
    assert_eq!(seek_target(65., 0.), Some(65.));
    assert!(seek_target(f64::INFINITY, 0.).is_none());
    assert!(seek_target(f64::NAN, 0.).is_none());
    assert!(seek_target(f64::MAX, 0.).unwrap() * 1e9 < u64::MAX as f64);
}

#[test]
fn queue_retains_order_and_stops_at_boundaries() {
    let mut queue = PlayQueue::default();
    assert_eq!(queue.step(1), None);
    queue.replace(vec!["b".into(), "a".into()]);
    assert_eq!(queue.step(-1), None);
    assert_eq!(queue.step(1).as_deref(), Some("a"));
    assert_eq!(queue.step(1), None);
    assert_eq!(queue.position(), (2, 2));
    assert_eq!(queue.step(-1).as_deref(), Some("b"));
    queue.replace(vec!["c".into()]);
    assert_eq!(queue.current(), Some("c"));
}

//! Per-window interaction timelines. Pointer states use steady time rather
//! than frame counts. Idle controls hold their endpoint without a timer.
use std::collections::HashMap;
use std::time::Instant;

/// WM_TIMER rounds requests to the next scheduler tick. On a 15.6 ms
/// clock, requesting 16 ms can span two ticks. Keep the timer local and
/// short-lived; leave the system timer resolution alone.
pub const FRAME_MS: u32 = 12;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Channel {
    Hover,
    Press,
    Switch,
    SegmentX,
    SegmentWidth,
    Chevron,
    NavY,
    Marker,
}

#[derive(Clone, Copy, Default)]
pub struct Feedback {
    pub hover: f32,
    pub press: f32,
}

#[derive(Clone, Copy)]
struct Tween {
    start: Instant,
    from: f32,
    to: f32,
    duration: f32,
    frame: u64,
}

impl Tween {
    fn sample(&self, now: Instant, channel: Channel) -> (f32, bool) {
        if self.from == self.to {
            return (self.to, false);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32() / self.duration;
        if t >= 1.0 {
            return (self.to, false);
        }
        let amount = match channel {
            Channel::Press if self.to == 0.0 => {
                // A single, very small recoil as the key returns to its seat.
                let s = 1.35;
                1.0 + (t - 1.0).powi(2) * ((s + 1.0) * (t - 1.0) + s)
            }
            Channel::Switch
            | Channel::SegmentX
            | Channel::SegmentWidth
            | Channel::Chevron
            | Channel::NavY
            | Channel::Marker => super::morph::ease(t),
            _ => 1.0 - (1.0 - t).powi(3),
        };
        (self.from + (self.to - self.from) * amount, true)
    }
}

#[derive(Default)]
pub struct Motion {
    now: Option<Instant>,
    frame: u64,
    tracks: HashMap<(Channel, u64), Tween>,
    moving: bool,
}

impl Motion {
    pub fn begin(&mut self, now: Instant, enabled: bool) {
        self.now = enabled.then_some(now);
        self.moving = false;
        let previous = self.frame;
        self.tracks.retain(|_, t| enabled && t.frame == previous);
        self.frame = previous.wrapping_add(1);
    }

    pub fn clear(&mut self) {
        self.now = None;
        self.moving = false;
        self.tracks.clear();
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    pub fn change_page(&mut self) {
        // The sidebar survives navigation. IDs inside the page are recycled.
        self.tracks.retain(|(channel, _), _| *channel == Channel::NavY);
    }

    pub fn value(&mut self, channel: Channel, id: u64, target: f32) -> f32 {
        let Some(now) = self.now else { return target };
        let track = self.tracks.entry((channel, id)).or_insert(Tween {
            start: now,
            from: target,
            to: target,
            duration: 1.0,
            frame: self.frame,
        });
        track.frame = self.frame;
        if channel == Channel::Marker && track.from == track.to && (track.to - target).abs() < 0.004 {
            // A subpixel meter change costs no additional frames.
            track.from = target;
            track.to = target;
        } else if (track.to - target).abs() > 0.0001 {
            track.from = track.sample(now, channel).0;
            if channel == Channel::Press {
                // Both OS events can arrive before the next 16 ms frame.
                if target > 0.0 {
                    track.from = track.from.max(0.38);
                } else {
                    track.from = track.from.max(0.64);
                }
            }
            track.to = target;
            track.start = now;
            track.duration = match channel {
                Channel::Hover if target > 0.0 => 0.13,
                Channel::Hover => 0.19,
                Channel::Press if target > 0.0 => 0.072,
                Channel::Press => 0.21,
                Channel::Switch => 0.245,
                Channel::Chevron => 0.235,
                Channel::SegmentX | Channel::SegmentWidth | Channel::NavY => 0.255,
                Channel::Marker => 0.275,
            };
        }
        let (value, moving) = track.sample(now, channel);
        self.moving |= moving;
        if !moving {
            track.from = track.to;
        }
        value
    }

    pub fn feedback(&mut self, id: u32, hovered: bool, pressed: bool) -> Feedback {
        if id == 0 {
            return Feedback::default();
        }
        Feedback {
            hover: self.value(Channel::Hover, id.into(), (hovered || pressed) as u8 as f32),
            press: self.value(Channel::Press, id.into(), pressed as u8 as f32),
        }
    }
}

pub fn system_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut enabled = 1i32;
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut i32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    enabled != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn short_press_releases_and_does_not_run_at_rest() {
        let time = Instant::now();
        let mut motion = Motion::default();
        motion.begin(time, true);
        assert_eq!(motion.feedback(7, false, false).press, 0.0);
        assert!(!motion.moving());
        motion.begin(time, true);
        assert!(motion.feedback(7, true, true).press > 0.3);
        motion.begin(time + Duration::from_millis(5), true);
        assert!(motion.feedback(7, false, false).press >= 0.6);
        assert!(motion.moving());
        motion.begin(time + Duration::from_secs(1), true);
        let f = motion.feedback(7, false, false);
        assert_eq!((f.hover, f.press), (0.0, 0.0));
        assert!(!motion.moving());
    }

    #[test]
    fn toggle_reverses_from_its_visible_state_and_reduced_motion_is_immediate() {
        let mut m = Motion::default();
        let now = Instant::now();
        m.begin(now, true);
        m.value(Channel::Switch, 1, 0.0);
        m.begin(now, true);
        m.value(Channel::Switch, 1, 1.0);
        let middle = now + Duration::from_millis(60);
        m.begin(middle, true);
        let p = m.value(Channel::Switch, 1, 1.0);
        assert!(p > 0.0 && p < 1.0);
        m.begin(middle, true);
        assert_eq!(m.value(Channel::Switch, 1, 0.0), p);
        m.begin(middle, false);
        assert_eq!(m.value(Channel::Switch, 1, 1.0), 1.0);
        assert!(!m.moving());
        assert!(m.tracks.is_empty());
    }
}

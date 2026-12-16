//! The teleprompter's reading pace: the range the speed slider and the arrow
//! keys share, and the lock that keeps a tuned pace from moving.
//!
//! The window in `apps/desktop-gpui` draws the slider; this is the arithmetic
//! behind it, kept here so it builds and tests without the gpui workspace.

/// `min="60" max="350" step="5"` on the scroll-speed range.
pub const WPM_MIN: u32 = 60;
pub const WPM_MAX: u32 = 350;
pub const WPM_STEP: u32 = 5;

/// One Up/Down press.
pub const WPM_KEY_STEP: i32 = 10;

/// A speed on the slider's grid: a multiple of [`WPM_STEP`] inside
/// [`WPM_MIN`]..=[`WPM_MAX`].
pub fn clamp_speed(words_per_minute: i32) -> u32 {
    let span = (WPM_MAX - WPM_MIN) / WPM_STEP;
    // Checked against the ends before any arithmetic: an extreme delta must
    // saturate, not overflow.
    if words_per_minute <= WPM_MIN as i32 {
        return WPM_MIN;
    }
    if words_per_minute >= WPM_MAX as i32 {
        return WPM_MAX;
    }
    let steps = ((words_per_minute - WPM_MIN as i32) as f32 / WPM_STEP as f32).round() as u32;
    WPM_MIN + steps.min(span) * WPM_STEP
}

/// What the speed becomes after one change, or `None` when the lock holds it
/// or the change lands on the pace already set.
pub fn speed_after(current: u32, delta: i32, locked: bool) -> Option<u32> {
    if locked {
        return None;
    }
    let next = clamp_speed(current as i32 + delta);
    (next != current).then_some(next)
}

/// The slider thumb's position, 0 to 1, for a pace.
pub fn speed_fraction(words_per_minute: u32) -> f32 {
    (words_per_minute as f32 - WPM_MIN as f32) / (WPM_MAX - WPM_MIN) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_stays_on_the_five_word_grid() {
        assert_eq!(clamp_speed(150), 150);
        assert_eq!(clamp_speed(152), 150);
        assert_eq!(clamp_speed(153), 155);
        // The arrow keys step by 10, which is already on the grid.
        assert_eq!(clamp_speed(150 + WPM_KEY_STEP), 160);
        assert_eq!(clamp_speed(WPM_MIN as i32 - WPM_KEY_STEP), WPM_MIN);
        assert_eq!(clamp_speed(WPM_MAX as i32 + WPM_KEY_STEP), WPM_MAX);
        assert_eq!(clamp_speed(i32::MAX), WPM_MAX);
        assert_eq!(clamp_speed(i32::MIN), WPM_MIN);
    }

    #[test]
    fn the_lock_keeps_the_pace_and_a_change_that_lands_nowhere_is_ignored() {
        assert_eq!(speed_after(150, WPM_KEY_STEP, true), None);
        assert_eq!(speed_after(WPM_MIN, -WPM_KEY_STEP, false), None);
        assert_eq!(speed_after(WPM_MAX, WPM_KEY_STEP, false), None);
        assert_eq!(speed_after(150, WPM_KEY_STEP, false), Some(160));
        assert_eq!(speed_after(150, -WPM_KEY_STEP, false), Some(140));
    }

    #[test]
    fn the_thumb_tracks_the_pace_from_end_to_end() {
        assert_eq!(speed_fraction(WPM_MIN), 0.);
        assert_eq!(speed_fraction(WPM_MAX), 1.);
        assert!((speed_fraction(150) - 90. / 290.).abs() < 1e-6);
    }
}

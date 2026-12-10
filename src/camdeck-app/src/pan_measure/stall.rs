//! Telling that a turning camera has reached an end: readings that stop changing.

/// Counts readings in a row that barely change: the camera has reached an end when the count
/// reaches `need`. Works for positions (generic units) and for picture shifts alike.
#[derive(Clone, Debug)]
pub struct Stall {
    need: u32,
    eps: f32,
    last: Option<f32>,
    still: u32,
}

impl Stall {
    /// Stalled after `need` readings in a row that each differ from the one before by at most
    /// `eps`.
    pub fn new(need: u32, eps: f32) -> Self {
        Self {
            need,
            eps,
            last: None,
            still: 0,
        }
    }

    /// Feeds a reading (a position); returns whether the camera has stalled.
    pub fn position(&mut self, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let still = self
            .last
            .is_some_and(|last| (value - last).abs() <= self.eps);
        self.last = Some(value);
        self.count(still)
    }

    /// Feeds how much the picture moved since the last frame; returns whether it stalled.
    pub fn change(&mut self, change: f32) -> bool {
        self.count(change.is_finite() && change <= self.eps)
    }

    fn count(&mut self, still: bool) -> bool {
        self.still = if still { self.still + 1 } else { 0 };
        self.still >= self.need
    }
}

/// Whether a position step from `from` to `to` crossed the ±1 seam of the generic pan space
/// (a camera that turns all the way round wraps from one end to the other).
pub fn wrapped(from: f32, to: f32) -> bool {
    (to - from).abs() > 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stall_needs_several_still_readings_in_a_row() {
        let mut s = Stall::new(3, 0.002);
        assert!(!s.position(0.5));
        assert!(!s.position(0.4));
        assert!(!s.position(0.4)); // 1
        assert!(!s.position(0.401)); // 2
        assert!(!s.position(0.3)); // moved again: back to 0
        assert!(!s.position(0.3));
        assert!(!s.position(0.3));
        assert!(s.position(0.3));
        // A non-number neither counts nor resets.
        assert!(!Stall::new(1, 0.1).position(f32::NAN));
    }

    #[test]
    fn a_still_picture_is_a_stall_too() {
        let mut s = Stall::new(2, 1.5);
        assert!(!s.change(9.0));
        assert!(!s.change(1.0));
        assert!(s.change(0.5));
        assert!(!s.change(f32::NAN));
    }

    #[test]
    fn crossing_the_seam_is_a_wrap() {
        assert!(wrapped(-0.95, 0.97));
        assert!(!wrapped(0.2, 0.25));
    }
}

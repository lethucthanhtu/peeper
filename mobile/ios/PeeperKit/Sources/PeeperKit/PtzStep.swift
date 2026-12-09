import Foundation

/// Press-and-hold versus tap on the PTZ pad. A hold moves the camera until release; a tap is
/// so short that the camera would barely move, so it becomes a fixed step instead: the stop is
/// delayed until the step has run for `stepDuration`.
public enum PtzStep {
    /// How long one tap moves the camera, the same nudge VoiceOver users get.
    public static let stepDuration: TimeInterval = 0.4

    /// Seconds to wait after release before sending stop. A hold longer than one step stops at
    /// once; a tap stops once the step is complete. A negative hold (clock skew) counts as a tap.
    public static func stopDelay(heldFor held: TimeInterval) -> TimeInterval {
        max(0, stepDuration - max(0, held))
    }
}

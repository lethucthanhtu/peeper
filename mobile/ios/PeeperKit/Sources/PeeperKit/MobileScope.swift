import Foundation

/// Desktop features that are not on the phone yet (owner D12). Each shows a "Not on mobile yet"
/// cue where the feature would be, so people do not search for it.
public enum MissingFeature: String, CaseIterable, Identifiable, Sendable {
    case playback, presets, talk

    public var id: String { rawValue }

    /// Key in `Localizable.strings`.
    public var labelKey: String { "missing.\(rawValue)" }

    /// SF Symbol available on iOS 16.
    public var symbolName: String {
        switch self {
        case .playback: return "clock.arrow.circlepath"
        case .presets: return "star"
        case .talk: return "mic"
        }
    }

    /// The cues for one camera. Presets only make sense on a camera that can move.
    public static func cues(hasPtz: Bool) -> [MissingFeature] {
        allCases.filter { $0 != .presets || hasPtz }
    }
}

/// The app's own light or dark choice; `system` follows iOS.
public enum AppearanceChoice: String, CaseIterable, Identifiable, Sendable {
    case system, light, dark

    public var id: String { rawValue }

    /// Key in `Localizable.strings`.
    public var labelKey: String { "settings.appearance.\(rawValue)" }
}

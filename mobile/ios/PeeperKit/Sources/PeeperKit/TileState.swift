import Foundation

/// Mirrors the desktop tile states (`src/camdeck-app/src/ui/tile.rs`). State is never colour only:
/// every state has an SF Symbol, a word (a localisation key) and a tone for the dot.
public enum TileKind: String, CaseIterable, Sendable {
    case live, connecting, waking, failed, alarm, offline, paused

    /// Hearth state roles: ok / warn / bad / off.
    public enum Tone: String, Sendable {
        case ok, warn, bad, off
    }

    public var tone: Tone {
        switch self {
        case .live: return .ok
        case .connecting, .waking: return .warn
        case .failed, .alarm: return .bad
        case .offline, .paused: return .off
        }
    }

    /// SF Symbol available on iOS 16.
    public var symbolName: String {
        switch self {
        case .live: return "video.fill"
        case .connecting: return "arrow.triangle.2.circlepath"
        case .waking: return "moon.fill"
        case .failed: return "exclamationmark.triangle.fill"
        case .alarm: return "light.beacon.max.fill"
        case .offline: return "icloud.slash"
        case .paused: return "minus"
        }
    }

    /// Key in `Localizable.strings`.
    public var labelKey: String { "tile.state.\(rawValue)" }

    /// Whether the tile should show decoded video. Only these states can have frames.
    public var showsVideo: Bool {
        switch self {
        case .live, .alarm: return true
        case .connecting, .waking, .failed, .offline, .paused: return false
        }
    }

    /// Whether the shell should keep a live stream running, mirroring the Android
    /// `TileState.wantsStream()`. A failed or offline camera is left alone until a probe or a
    /// user action (such as a rename) clears it, so the tile does not retry every scene-phase
    /// change while the engine's own backoff is in effect.
    public var wantsStream: Bool {
        switch self {
        case .live, .alarm, .connecting, .waking: return true
        case .failed, .offline, .paused: return false
        }
    }
}

/// Why a stream ended, as reported by the engine's `VideoSink.onEnd`.
public enum StreamEndKind: String, CaseIterable, Sendable {
    case stopped, offline, authFailed, unsupported, error

    /// Key in `Localizable.strings`.
    public var messageKey: String { "stream.end.\(rawValue)" }

    /// The tile state to show after the stream ended. A stop requested by us is not a failure.
    public var tileState: TileKind {
        switch self {
        case .stopped: return .paused
        case .offline: return .offline
        case .authFailed, .unsupported, .error: return .failed
        }
    }
}
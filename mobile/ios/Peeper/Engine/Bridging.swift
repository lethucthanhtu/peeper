import Foundation
import PeeperKit

/// Maps between the generated UniFFI types and the app's own PeeperKit types. The generated names
/// (`TileState`, `NotificationKind`, `CameraSource`, `VideoCodec`) differ from the PeeperKit ones
/// (`TileKind`, `NoticeKind`, `SourceKind`, `VideoCodecKind`) on purpose, so both live in one target.
extension TileState {
    var kind: TileKind {
        switch self {
        case .live: return .live
        case .connecting: return .connecting
        case .waking: return .waking
        case .failed: return .failed
        case .alarm: return .alarm
        case .offline: return .offline
        case .paused: return .paused
        }
    }
}

extension CameraSource {
    var kind: SourceKind {
        switch self {
        case .lan: return .lan
        case .ezviz: return .ezviz
        case .imou: return .imou
        }
    }
}

extension NotificationKind {
    var kind: NoticeKind {
        switch self {
        case .person: return .person
        case .motion: return .motion
        case .sound: return .sound
        case .lowBattery: return .lowBattery
        case .offline: return .offline
        case .other: return .other
        }
    }
}

extension VideoCodec {
    var kind: VideoCodecKind {
        switch self {
        case .h264: return .h264
        case .h265: return .h265
        }
    }
}

extension StreamEnd {
    var kind: StreamEndKind {
        switch self {
        case .stopped: return .stopped
        case .offline: return .offline
        case .authFailed: return .authFailed
        case .unsupported: return .unsupported
        case .error: return .error
        }
    }
}

extension CameraInfo {
    var row: CameraRow {
        CameraRow(id: id, name: name, source: source.kind, model: model,
                  state: state.kind, hasPtz: hasPtz, hasLive: hasLive)
    }
}

extension NotificationItem {
    var row: NoticeRow {
        NoticeRow(id: id, cameraId: cameraId, cameraName: cameraName, kind: kind.kind,
                  at: at, read: read, picture: picture)
    }
}

extension LanInput {
    var engineInput: LanCameraInput {
        LanCameraInput(name: name, host: host, rtspPort: rtspPort, onvifPort: onvifPort,
                       username: username, password: password, mainPath: mainPath, subPath: subPath)
    }
}

extension EngineError {
    /// Catalogue key for the user-facing sentence. The diagnostic `detail` is never shown.
    var messageKey: String {
        switch self {
        case .InvalidInput: return "error.invalidInput"
        case .NotFound: return "error.notFound"
        case .AuthFailed: return "error.authFailed"
        case .Unreachable: return "error.unreachable"
        case .Unsupported: return "error.unsupported"
        case .Internal: return "error.internal"
        }
    }
}

enum ErrorText {
    static func message(_ error: Error) -> String {
        if let engine = error as? EngineError { return L10n.text(engine.messageKey) }
        return L10n.text("error.internal")
    }
}

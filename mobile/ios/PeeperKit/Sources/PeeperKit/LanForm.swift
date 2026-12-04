import Foundation

/// What the engine needs for `addLanCamera`. Mirrors `LanCameraInput`.
public struct LanInput: Equatable, Sendable {
    public var name: String
    public var host: String
    public var rtspPort: UInt16
    public var onvifPort: UInt16
    public var username: String?
    public var password: String?
    public var mainPath: String?
    public var subPath: String?
}

/// The LAN form, as typed. Same rules as the desktop add-camera dialog.
public struct LanForm: Equatable, Sendable {
    public static let defaultRtspPort: UInt16 = 554
    public static let defaultOnvifPort: UInt16 = 80

    public var name = ""
    public var host = ""
    public var rtspPort = ""
    public var onvifPort = ""
    public var username = ""
    public var password = ""
    public var mainPath = ""
    public var subPath = ""

    public init() {}

    public enum Problem: String, CaseIterable, Hashable, Sendable {
        case nameRequired, hostRequired, hostInvalid, rtspPortInvalid, onvifPortInvalid

        /// Key in `Localizable.strings`.
        public var messageKey: String { "add.lan.error.\(rawValue)" }
    }

    /// Characters that make a host unusable: a URL userinfo, path, query or fragment, a Windows
    /// separator, or whitespace.
    private static let forbiddenInHost = CharacterSet(charactersIn: "@/?#\\")
        .union(.whitespacesAndNewlines)

    /// Empty means the default; otherwise 1...65535 (0 and anything else is invalid).
    static func port(_ text: String, default fallback: UInt16) -> UInt16? {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty { return fallback }
        guard trimmed.allSatisfy({ $0.isASCII && $0.isNumber }),
              let value = UInt16(trimmed), value >= 1 else { return nil }
        return value
    }

    private static func optional(_ text: String) -> String? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    /// Problems in the order the fields appear on screen. Empty means valid.
    public var problems: [Problem] {
        var found: [Problem] = []
        if name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { found.append(.nameRequired) }
        let trimmedHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmedHost.isEmpty {
            found.append(.hostRequired)
        } else if trimmedHost.rangeOfCharacter(from: Self.forbiddenInHost) != nil {
            found.append(.hostInvalid)
        }
        if Self.port(rtspPort, default: Self.defaultRtspPort) == nil { found.append(.rtspPortInvalid) }
        if Self.port(onvifPort, default: Self.defaultOnvifPort) == nil { found.append(.onvifPortInvalid) }
        return found
    }

    /// The engine input, or nil while `problems` is not empty. The password is passed as typed.
    public var input: LanInput? {
        guard problems.isEmpty,
              let rtsp = Self.port(rtspPort, default: Self.defaultRtspPort),
              let onvif = Self.port(onvifPort, default: Self.defaultOnvifPort) else { return nil }
        return LanInput(
            name: name.trimmingCharacters(in: .whitespacesAndNewlines),
            host: host.trimmingCharacters(in: .whitespacesAndNewlines),
            rtspPort: rtsp,
            onvifPort: onvif,
            username: Self.optional(username),
            password: password.isEmpty ? nil : password,
            mainPath: Self.optional(mainPath),
            subPath: Self.optional(subPath))
    }

    /// Fill name and host from a discovery result.
    public mutating func apply(discoveredHost: String, onvifPort discoveredPort: UInt16, name discoveredName: String) {
        host = discoveredHost
        onvifPort = discoveredPort == Self.defaultOnvifPort ? "" : String(discoveredPort)
        if name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { name = discoveredName }
    }
}

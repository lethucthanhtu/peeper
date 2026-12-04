import Foundation

public enum SourceKind: String, CaseIterable, Sendable {
    case lan, ezviz, imou
}

/// One camera as the UI needs it. The app maps the engine's `CameraInfo` into this.
public struct CameraRow: Identifiable, Equatable, Sendable {
    public let id: String
    public var name: String
    public var source: SourceKind
    public var model: String
    public var state: TileKind
    public var hasPtz: Bool
    public var hasLive: Bool

    public init(id: String, name: String, source: SourceKind, model: String,
                state: TileKind, hasPtz: Bool, hasLive: Bool) {
        self.id = id
        self.name = name
        self.source = source
        self.model = model
        self.state = state
        self.hasPtz = hasPtz
        self.hasLive = hasLive
    }
}

/// Source chips on the Camera tab: Tat ca N / LAN / EZVIZ / Imou.
public enum SourceFilter: String, CaseIterable, Identifiable, Sendable {
    case all, lan, ezviz, imou

    public var id: String { rawValue }

    /// Key in `Localizable.strings`.
    public var labelKey: String { "filter.source.\(rawValue)" }

    public func matches(_ source: SourceKind) -> Bool {
        switch self {
        case .all: return true
        case .lan: return source == .lan
        case .ezviz: return source == .ezviz
        case .imou: return source == .imou
        }
    }
}

public enum CameraFilters {
    /// Count per chip. `all` is the total; a source with no cameras has count 0.
    public static func counts(_ rows: [CameraRow]) -> [SourceFilter: Int] {
        var result: [SourceFilter: Int] = [:]
        for filter in SourceFilter.allCases {
            result[filter] = rows.filter { filter.matches($0.source) }.count
        }
        return result
    }

    public static func apply(_ filter: SourceFilter, to rows: [CameraRow]) -> [CameraRow] {
        rows.filter { filter.matches($0.source) }
    }
}

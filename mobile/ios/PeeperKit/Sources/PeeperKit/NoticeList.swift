import Foundation

public enum NoticeKind: String, CaseIterable, Sendable {
    case person, motion, sound, lowBattery, offline, other

    /// Key in `Localizable.strings`.
    public var labelKey: String { "notice.kind.\(rawValue)" }

    public var symbolName: String {
        switch self {
        case .person: return "person.fill"
        case .motion: return "figure.walk.motion"
        case .sound: return "waveform"
        case .lowBattery: return "battery.25"
        case .offline: return "icloud.slash"
        case .other: return "bell.fill"
        }
    }
}

/// One notification as the UI needs it. The app maps the engine's `NotificationItem` into this.
public struct NoticeRow: Identifiable, Equatable, Sendable {
    public let id: String
    public var cameraId: String
    public var cameraName: String
    public var kind: NoticeKind
    /// Unix seconds.
    public var at: Int64
    public var read: Bool
    public var picture: Data?

    public init(id: String, cameraId: String, cameraName: String, kind: NoticeKind,
                at: Int64, read: Bool, picture: Data?) {
        self.id = id
        self.cameraId = cameraId
        self.cameraName = cameraName
        self.kind = kind
        self.at = at
        self.read = read
        self.picture = picture
    }
}

/// Filter chips on the Notifications tab.
public enum NoticeFilter: String, CaseIterable, Identifiable, Sendable {
    case all, person, motion, other

    public var id: String { rawValue }

    /// Key in `Localizable.strings`.
    public var labelKey: String { "filter.notice.\(rawValue)" }

    public func matches(_ kind: NoticeKind) -> Bool {
        switch self {
        case .all: return true
        case .person: return kind == .person
        case .motion: return kind == .motion
        case .other: return kind != .person && kind != .motion
        }
    }
}

public enum NoticeFilters {
    public static func counts(_ rows: [NoticeRow]) -> [NoticeFilter: Int] {
        var result: [NoticeFilter: Int] = [:]
        for filter in NoticeFilter.allCases {
            result[filter] = rows.filter { filter.matches($0.kind) }.count
        }
        return result
    }

    public static func apply(_ filter: NoticeFilter, to rows: [NoticeRow]) -> [NoticeRow] {
        rows.filter { filter.matches($0.kind) }
    }

    /// Badge on the tab bar.
    public static func unreadCount(_ rows: [NoticeRow]) -> Int {
        rows.filter { !$0.read }.count
    }

    /// Newest first, the order the engine returns them in; used to merge a live notification in.
    public static func inserting(_ row: NoticeRow, into rows: [NoticeRow]) -> [NoticeRow] {
        var list = rows.filter { $0.id != row.id }
        list.append(row)
        return list.sorted { $0.at > $1.at }
    }
}

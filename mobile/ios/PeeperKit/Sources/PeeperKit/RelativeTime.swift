import Foundation

/// The five wordings of the desktop app (`Key::TimeJustNow` ... `Key::TimeDaysAgo`). `minutes`,
/// `hours` and `days` are templates with an `{n}` placeholder. The app fills them from
/// `Localizable.strings`, so this file holds no user-visible text.
public struct RelativeTimeTemplates: Equatable, Sendable {
    public var justNow: String
    public var minutes: String
    public var hours: String
    public var yesterday: String
    public var days: String

    public init(justNow: String, minutes: String, hours: String, yesterday: String, days: String) {
        self.justNow = justNow
        self.minutes = minutes
        self.hours = hours
        self.yesterday = yesterday
        self.days = days
    }
}

public enum RelativeTime {
    public enum Bucket: Equatable, Sendable {
        case justNow
        case minutes(Int)
        case hours(Int)
        case yesterday
        case days(Int)
    }

    /// Elapsed time only, no calendar: under a minute is "just now", under an hour is minutes,
    /// under a day is hours, 24 to 47 hours is "yesterday", then whole days. A timestamp in the
    /// future (clock skew between the camera cloud and the phone) counts as "just now".
    public static func bucket(at: Int64, now: Int64) -> Bucket {
        let elapsed = max(0, now - at)
        switch elapsed {
        case ..<60: return .justNow
        case ..<3_600: return .minutes(Int(elapsed / 60))
        case ..<86_400: return .hours(Int(elapsed / 3_600))
        case ..<172_800: return .yesterday
        default: return .days(Int(elapsed / 86_400))
        }
    }

    public static func format(at: Int64, now: Int64, templates t: RelativeTimeTemplates) -> String {
        switch bucket(at: at, now: now) {
        case .justNow: return t.justNow
        case .minutes(let n): return t.minutes.replacingOccurrences(of: "{n}", with: String(n))
        case .hours(let n): return t.hours.replacingOccurrences(of: "{n}", with: String(n))
        case .yesterday: return t.yesterday
        case .days(let n): return t.days.replacingOccurrences(of: "{n}", with: String(n))
        }
    }
}

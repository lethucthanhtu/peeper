import Foundation
import PeeperKit

/// Every user-visible string goes through here, so the key set stays in the catalogues.
enum L10n {
    static func text(_ key: String) -> String {
        NSLocalizedString(key, comment: "")
    }

    static func format(_ key: String, _ args: CVarArg...) -> String {
        String(format: text(key), locale: Locale.current, arguments: args)
    }

    /// Templates for `RelativeTime`, from the active catalogue.
    static var timeTemplates: RelativeTimeTemplates {
        RelativeTimeTemplates(
            justNow: text("time.justNow"),
            minutes: text("time.minutes"),
            hours: text("time.hours"),
            yesterday: text("time.yesterday"),
            days: text("time.days"))
    }

    static func relative(_ at: Int64, now: Int64 = Int64(Date().timeIntervalSince1970)) -> String {
        RelativeTime.format(at: at, now: now, templates: timeTemplates)
    }
}

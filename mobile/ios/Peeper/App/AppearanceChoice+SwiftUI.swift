import PeeperKit
import SwiftUI

extension AppearanceChoice {
    /// `UserDefaults` key the app and Settings share through `@AppStorage`.
    static let storageKey = "appearance"

    /// The scheme to force, or nil to follow iOS.
    var colorScheme: ColorScheme? {
        switch self {
        case .system: return nil
        case .light: return .light
        case .dark: return .dark
        }
    }
}

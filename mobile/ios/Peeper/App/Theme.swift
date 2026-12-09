import PeeperKit
import SwiftUI

/// Hearth tokens from `src/camdeck-app/src/ui/theme.rs`, sRGB, light and dark.
enum Hearth {
    static let accent = Color("AccentColor")
    static let accentFill = adaptive(light: (32, 96, 206), dark: (40, 104, 214))
    static let accentFillHover = adaptive(light: (24, 80, 180), dark: (33, 92, 196))
    static let onAccent = Color.white

    static let bgApp = adaptive(light: (246, 243, 238), dark: (20, 21, 23))
    static let bgPanel = adaptive(light: (255, 255, 255), dark: (28, 30, 33))
    static let bgRaised = adaptive(light: (255, 255, 255), dark: (37, 40, 44))
    static let bgCard = adaptive(light: (249, 247, 243), dark: (42, 45, 50))
    static let bgTile = srgb(9, 10, 12)
    static let border = adaptive(light: (226, 221, 211), dark: (47, 51, 56))
    static let text = adaptive(light: (31, 29, 26), dark: (236, 234, 230))
    static let textMuted = adaptive(light: (88, 83, 74), dark: (180, 177, 170))
    static let textFaint = adaptive(light: (102, 95, 85), dark: (156, 153, 143))
    static let accentSoft = adaptive(light: (228, 236, 249), dark: (38, 50, 69))

    /// State tones. Online green, warning amber, danger red, offline grey.
    static func tone(_ tone: TileKind.Tone) -> Color {
        switch tone {
        case .ok: return adaptive(light: (14, 104, 68), dark: (61, 214, 140))
        case .warn: return adaptive(light: (134, 80, 0), dark: (245, 181, 68))
        case .bad: return adaptive(light: (174, 42, 42), dark: (242, 123, 123))
        case .off: return adaptive(light: (81, 92, 107), dark: (154, 163, 177))
        }
    }

    /// Danger used as a fill, for example the alarm badge.
    static let dangerFill = adaptive(light: (184, 38, 42), dark: (184, 42, 46))

    private static func srgb(_ r: Double, _ g: Double, _ b: Double) -> Color {
        Color(.sRGB, red: r / 255, green: g / 255, blue: b / 255, opacity: 1)
    }

    private static func adaptive(light: (Double, Double, Double), dark: (Double, Double, Double)) -> Color {
        Color(UIColor { traits in
            let c = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(red: c.0 / 255, green: c.1 / 255, blue: c.2 / 255, alpha: 1)
        })
    }
}

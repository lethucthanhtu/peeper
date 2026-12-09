import Foundation

/// Picks the catalogue key for a counted phrase, so English never says "1 cameras". The `.one`
/// and `.other` keys both exist in every catalogue; Vietnamese simply uses the same text.
public enum Plural {
    public static func key(_ base: String, count: Int) -> String {
        count == 1 ? "\(base).one" : "\(base).other"
    }
}

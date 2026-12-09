import XCTest
@testable import PeeperKit

/// The Vietnamese and English catalogues must have identical keys, and every key PeeperKit asks for
/// must exist in both. This runs on the host, so it reads the .strings files directly.
final class CatalogParityTests: XCTestCase {
    private var viKeys: Set<String> = []
    private var enKeys: Set<String> = []

    override func setUp() {
        super.setUp()
        viKeys = keys(in: catalog("vi"))
        enKeys = keys(in: catalog("en"))
    }

    func testIdenticalKeySets() {
        XCTAssertEqual(viKeys, enKeys, "vi and en catalogues differ: missing in en \(viKeys.subtracting(enKeys)), missing in vi \(enKeys.subtracting(viKeys))")
    }

    func testPeeperKitKeysExist() {
        let required = allPeeperKitKeys()
        XCTAssertTrue(required.isSubset(of: viKeys), "missing in vi: \(required.subtracting(viKeys))")
        XCTAssertTrue(required.isSubset(of: enKeys), "missing in en: \(required.subtracting(enKeys))")
    }

    private func allPeeperKitKeys() -> Set<String> {
        var keys = Set<String>()
        for state in TileKind.allCases { keys.insert(state.labelKey) }
        for kind in StreamEndKind.allCases { keys.insert(kind.messageKey) }
        for source in SourceFilter.allCases { keys.insert(source.labelKey) }
        for kind in NoticeKind.allCases { keys.insert(kind.labelKey) }
        for filter in NoticeFilter.allCases { keys.insert(filter.labelKey) }
        for problem in LanForm.Problem.allCases { keys.insert(problem.messageKey) }
        for feature in MissingFeature.allCases { keys.insert(feature.labelKey) }
        for choice in AppearanceChoice.allCases { keys.insert(choice.labelKey) }
        keys.insert(Plural.key("settings.accounts.row", count: 1))
        keys.insert(Plural.key("settings.accounts.row", count: 2))
        return keys
    }

    /// The catalogues live in the app target, three levels above this file's package:
    /// mobile/ios/PeeperKit/Tests/PeeperKitTests/ -> mobile/ios/Peeper/Resources/<lang>.lproj.
    private func catalog(_ lang: String, file: StaticString = #filePath) -> String {
        let tests = URL(fileURLWithPath: "\(file)").deletingLastPathComponent()
        let ios = tests.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let url = ios.appendingPathComponent("Peeper/Resources/\(lang).lproj/Localizable.strings")
        let text = try? String(contentsOf: url, encoding: .utf8)
        XCTAssertNotNil(text, "cannot read \(url.path)")
        return text ?? ""
    }

    private func keys(in text: String) -> Set<String> {
        var result = Set<String>()
        let pattern = #""([^"]+)"\s*="#
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return result }
        let range = NSRange(text.startIndex..., in: text)
        regex.enumerateMatches(in: text, range: range) { match, _, _ in
            guard let match, let r = Range(match.range(at: 1), in: text) else { return }
            result.insert(String(text[r]))
        }
        return result
    }
}

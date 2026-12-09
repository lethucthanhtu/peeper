import XCTest
@testable import PeeperKit

final class MobileUxTests: XCTestCase {
    func testTapRunsAFullStepAndHoldStopsAtOnce() {
        XCTAssertEqual(PtzStep.stopDelay(heldFor: 0), PtzStep.stepDuration, accuracy: 0.0001)
        XCTAssertEqual(PtzStep.stopDelay(heldFor: 0.1), 0.3, accuracy: 0.0001)
        XCTAssertEqual(PtzStep.stopDelay(heldFor: 0.4), 0)
        XCTAssertEqual(PtzStep.stopDelay(heldFor: 3), 0)
        XCTAssertEqual(PtzStep.stopDelay(heldFor: -1), PtzStep.stepDuration, accuracy: 0.0001)
    }

    func testPluralKeyNeverSaysOneCameras() {
        XCTAssertEqual(Plural.key("settings.accounts.row", count: 1), "settings.accounts.row.one")
        XCTAssertEqual(Plural.key("settings.accounts.row", count: 0), "settings.accounts.row.other")
        XCTAssertEqual(Plural.key("settings.accounts.row", count: 2), "settings.accounts.row.other")
    }

    func testOnlyThePolicyErrorMeansLocalNetworkDenied() {
        XCTAssertEqual(LocalNetworkVerdict.fromBrowseError(-65570), .denied)
        XCTAssertEqual(LocalNetworkVerdict.fromBrowseError(-65555), .unknown)
        XCTAssertEqual(LocalNetworkVerdict.fromBrowseError(0), .unknown)
    }

    func testPresetsCueOnlyOnCamerasThatMove() {
        XCTAssertEqual(MissingFeature.cues(hasPtz: true), [.playback, .presets, .talk])
        XCTAssertEqual(MissingFeature.cues(hasPtz: false), [.playback, .talk])
        XCTAssertEqual(Set(MissingFeature.allCases.map(\.symbolName)).count, MissingFeature.allCases.count)
    }
}

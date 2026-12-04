import XCTest
@testable import PeeperKit

final class TileStateTests: XCTestCase {
    func testEveryStateHasIconWordAndTone() {
        XCTAssertEqual(TileKind.allCases.count, 7)
        for kind in TileKind.allCases {
            XCTAssertFalse(kind.symbolName.isEmpty, "\(kind) needs an icon")
            XCTAssertEqual(kind.labelKey, "tile.state.\(kind.rawValue)")
        }
        // State is never colour only: no two states share an icon.
        XCTAssertEqual(Set(TileKind.allCases.map(\.symbolName)).count, TileKind.allCases.count)
    }

    func testTonesMatchTheDesktopApp() {
        XCTAssertEqual(TileKind.live.tone, .ok)
        XCTAssertEqual(TileKind.connecting.tone, .warn)
        XCTAssertEqual(TileKind.waking.tone, .warn)
        XCTAssertEqual(TileKind.failed.tone, .bad)
        XCTAssertEqual(TileKind.alarm.tone, .bad)
        XCTAssertEqual(TileKind.offline.tone, .off)
        XCTAssertEqual(TileKind.paused.tone, .off)
    }

    func testOnlyLiveAndAlarmShowVideo() {
        let withVideo = TileKind.allCases.filter(\.showsVideo)
        XCTAssertEqual(Set(withVideo), [.live, .alarm])
    }

    func testOfflineAndFailedTilesAreNotAskedToStream() {
        let wanting = TileKind.allCases.filter(\.wantsStream)
        XCTAssertEqual(Set(wanting), [.live, .alarm, .connecting, .waking])
    }

    func testStreamEndMapsToTileState() {
        XCTAssertEqual(StreamEndKind.stopped.tileState, .paused)
        XCTAssertEqual(StreamEndKind.offline.tileState, .offline)
        XCTAssertEqual(StreamEndKind.authFailed.tileState, .failed)
        XCTAssertEqual(StreamEndKind.unsupported.tileState, .failed)
        XCTAssertEqual(StreamEndKind.error.tileState, .failed)
        XCTAssertEqual(StreamEndKind.authFailed.messageKey, "stream.end.authFailed")
    }
}

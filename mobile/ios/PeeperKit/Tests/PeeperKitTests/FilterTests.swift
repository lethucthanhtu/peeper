import XCTest
@testable import PeeperKit

final class FilterTests: XCTestCase {
    private func camera(_ id: String, _ source: SourceKind) -> CameraRow {
        CameraRow(id: id, name: id, source: source, model: "", state: .live, hasPtz: false, hasLive: true)
    }

    func testCameraCountsPerChip() {
        let rows = [camera("a", .lan), camera("b", .lan), camera("c", .ezviz), camera("d", .imou), camera("e", .ezviz)]
        let counts = CameraFilters.counts(rows)
        XCTAssertEqual(counts[.all], 5)
        XCTAssertEqual(counts[.lan], 2)
        XCTAssertEqual(counts[.ezviz], 2)
        XCTAssertEqual(counts[.imou], 1)
    }

    func testEmptyListHasZeroEverywhere() {
        let counts = CameraFilters.counts([])
        for filter in SourceFilter.allCases { XCTAssertEqual(counts[filter], 0) }
    }

    func testCameraFilterKeepsOrder() {
        let rows = [camera("a", .ezviz), camera("b", .lan), camera("c", .ezviz)]
        XCTAssertEqual(CameraFilters.apply(.ezviz, to: rows).map(\.id), ["a", "c"])
        XCTAssertEqual(CameraFilters.apply(.all, to: rows).map(\.id), ["a", "b", "c"])
        XCTAssertTrue(CameraFilters.apply(.imou, to: rows).isEmpty)
    }

    private func notice(_ id: String, _ kind: NoticeKind, at: Int64 = 0, read: Bool = false) -> NoticeRow {
        NoticeRow(id: id, cameraId: "cam", cameraName: "Cam", kind: kind, at: at, read: read, picture: nil)
    }

    func testNoticeChipsGroupOtherKinds() {
        let rows = [notice("1", .person), notice("2", .motion), notice("3", .sound),
                    notice("4", .lowBattery), notice("5", .offline), notice("6", .other)]
        let counts = NoticeFilters.counts(rows)
        XCTAssertEqual(counts[.all], 6)
        XCTAssertEqual(counts[.person], 1)
        XCTAssertEqual(counts[.motion], 1)
        XCTAssertEqual(counts[.other], 4)
        XCTAssertEqual(NoticeFilters.apply(.other, to: rows).map(\.id), ["3", "4", "5", "6"])
    }

    func testUnreadBadge() {
        let rows = [notice("1", .person, read: true), notice("2", .motion), notice("3", .sound)]
        XCTAssertEqual(NoticeFilters.unreadCount(rows), 2)
        XCTAssertEqual(NoticeFilters.unreadCount([]), 0)
    }

    func testLiveNotificationIsMergedNewestFirstWithoutDuplicates() {
        let rows = [notice("b", .motion, at: 200), notice("a", .person, at: 100)]
        let merged = NoticeFilters.inserting(notice("c", .sound, at: 300), into: rows)
        XCTAssertEqual(merged.map(\.id), ["c", "b", "a"])
        let again = NoticeFilters.inserting(notice("b", .motion, at: 200, read: true), into: merged)
        XCTAssertEqual(again.map(\.id), ["c", "b", "a"])
        XCTAssertTrue(again[1].read)
    }
}

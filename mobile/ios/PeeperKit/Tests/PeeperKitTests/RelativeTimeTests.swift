import XCTest
@testable import PeeperKit

final class RelativeTimeTests: XCTestCase {
    private let vi = RelativeTimeTemplates(
        justNow: "Vừa xong", minutes: "{n} phút trước", hours: "{n} giờ trước",
        yesterday: "Hôm qua", days: "{n} ngày trước")
    private let en = RelativeTimeTemplates(
        justNow: "Just now", minutes: "{n}m ago", hours: "{n}h ago",
        yesterday: "Yesterday", days: "{n}d ago")

    private let now: Int64 = 1_700_000_000

    func testBucketEdges() {
        XCTAssertEqual(RelativeTime.bucket(at: now - 0, now: now), .justNow)
        XCTAssertEqual(RelativeTime.bucket(at: now - 59, now: now), .justNow)
        XCTAssertEqual(RelativeTime.bucket(at: now - 60, now: now), .minutes(1))
        XCTAssertEqual(RelativeTime.bucket(at: now - 3599, now: now), .minutes(59))
        XCTAssertEqual(RelativeTime.bucket(at: now - 3600, now: now), .hours(1))
        XCTAssertEqual(RelativeTime.bucket(at: now - 86399, now: now), .hours(23))
        XCTAssertEqual(RelativeTime.bucket(at: now - 86400, now: now), .yesterday)
        XCTAssertEqual(RelativeTime.bucket(at: now - 172799, now: now), .yesterday)
        XCTAssertEqual(RelativeTime.bucket(at: now - 172800, now: now), .days(2))
        // Future timestamp (clock skew) is "just now".
        XCTAssertEqual(RelativeTime.bucket(at: now + 3600, now: now), .justNow)
    }

    func testViFormatting() {
        XCTAssertEqual(RelativeTime.format(at: now - 30, now: now, templates: vi), "Vừa xong")
        XCTAssertEqual(RelativeTime.format(at: now - 120, now: now, templates: vi), "2 phút trước")
        XCTAssertEqual(RelativeTime.format(at: now - 7200, now: now, templates: vi), "2 giờ trước")
        XCTAssertEqual(RelativeTime.format(at: now - 90000, now: now, templates: vi), "Hôm qua")
        XCTAssertEqual(RelativeTime.format(at: now - 259200, now: now, templates: vi), "3 ngày trước")
    }

    func testEnFormatting() {
        XCTAssertEqual(RelativeTime.format(at: now - 30, now: now, templates: en), "Just now")
        XCTAssertEqual(RelativeTime.format(at: now - 120, now: now, templates: en), "2m ago")
        XCTAssertEqual(RelativeTime.format(at: now - 7200, now: now, templates: en), "2h ago")
        XCTAssertEqual(RelativeTime.format(at: now - 90000, now: now, templates: en), "Yesterday")
        XCTAssertEqual(RelativeTime.format(at: now - 259200, now: now, templates: en), "3d ago")
    }
}

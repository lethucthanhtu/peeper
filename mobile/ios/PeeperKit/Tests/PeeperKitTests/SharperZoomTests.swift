import XCTest
@testable import PeeperKit

final class SharperZoomTests: XCTestCase {
    func testLabelMatchesDesktopFormat() {
        XCTAssertEqual(SharperZoom.label(scale: 1), "1.0\u{00D7}")
        XCTAssertEqual(SharperZoom.label(scale: 2.5), "2.5\u{00D7}")
        XCTAssertEqual(SharperZoom.label(scale: 99), "8.0\u{00D7}")
        XCTAssertEqual(SharperZoom.label(scale: 0.2), "1.0\u{00D7}")
    }

    func testScaleIsClampedAndIsZoomedHasATolerance() {
        XCTAssertEqual(ZoomState().zoomed(by: 100).scale, 8)
        XCTAssertEqual(ZoomState().zoomed(by: 0.1).scale, 1)
        XCTAssertFalse(ZoomState(scale: 1.0005).isZoomed)
        XCTAssertTrue(ZoomState(scale: 1.01).isZoomed)
        XCTAssertEqual(ZoomState().zoomed(by: .nan), ZoomState())
        XCTAssertEqual(ZoomState().zoomed(by: -2), ZoomState())
    }

    func testPanIsIgnoredAtOneXAndClampedWhenZoomed() {
        XCTAssertEqual(ZoomState().panned(dx: 0.3, dy: 0.3), ZoomState())
        let zoomed = ZoomState().zoomed(by: 2).panned(dx: 5, dy: -5)
        XCTAssertEqual(zoomed.panX, 0.5, accuracy: 1e-9)
        XCTAssertEqual(zoomed.panY, -0.5, accuracy: 1e-9)
    }

    func testZoomingBackToOneXRecentres() {
        let zoomed = ZoomState().zoomed(by: 3, focusX: 0.4, focusY: -0.2)
        let back = zoomed.zoomed(by: 0.01, focusX: 0.4, focusY: -0.2)
        XCTAssertEqual(back, ZoomState())
    }

    func testPointUnderTheFocusStaysPut() {
        let focusX = 0.25
        let state = ZoomState().zoomed(by: 2, focusX: focusX, focusY: 0)
        // A point at the focus before zoom sits at focus; after a 2x zoom around it, still there.
        XCTAssertEqual(state.panX, focusX - focusX * 2, accuracy: 1e-9)
    }

    func testResetGoesToOneX() {
        XCTAssertEqual(ZoomState(scale: 4, panX: 0.2, panY: 0.1).reset(), ZoomState())
    }

}

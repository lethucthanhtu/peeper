import XCTest

/// Launch smoke test: the app opens to its tabs (or, when the engine cannot start in the
/// simulator, to the startup error with Try again) and leaves a screenshot in the result bundle.
/// It needs no camera and no account, and it uses identifiers, not words, so the language does
/// not matter.
final class SmokeUITests: XCTestCase {
    override func setUp() {
        super.setUp()
        continueAfterFailure = false
    }

    func testLaunchShowsTabsOrStartupError() {
        let app = XCUIApplication()
        app.launch()

        let tabs = app.tabBars.firstMatch
        let retry = app.buttons["startup.retry"]
        let deadline = Date().addingTimeInterval(20)
        while Date() < deadline, !tabs.exists, !retry.exists {
            _ = tabs.waitForExistence(timeout: 1)
        }
        XCTAssertTrue(tabs.exists || retry.exists, "neither the tab bar nor the startup error appeared")

        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "launch"
        shot.lifetime = .keepAlways
        add(shot)
    }

    func testLandscapeKeepsTheAppUsable() {
        let app = XCUIApplication()
        app.launch()
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 10))

        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "launch-landscape"
        shot.lifetime = .keepAlways
        add(shot)
    }
}

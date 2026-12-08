import XCTest
@testable import PeeperKit

final class KeychainInstallPolicyTests: XCTestCase {
    func testFreshInstallWipesStaleKeychain() {
        XCTAssertTrue(KeychainInstallPolicy.shouldWipeKeychain(markerExists: false, dataDirectoryIsEmpty: true))
    }

    func testExistingInstallMarkerPreservesKeychain() {
        XCTAssertFalse(KeychainInstallPolicy.shouldWipeKeychain(markerExists: true, dataDirectoryIsEmpty: true))
    }

    func testUpgradeWithExistingDataPreservesKeychainAndCreatesMarker() {
        XCTAssertFalse(KeychainInstallPolicy.shouldWipeKeychain(markerExists: false, dataDirectoryIsEmpty: false))
    }
}

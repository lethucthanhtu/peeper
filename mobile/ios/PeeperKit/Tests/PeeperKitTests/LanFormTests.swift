import XCTest
@testable import PeeperKit

final class LanFormTests: XCTestCase {
    func testDefaultsAndValidForm() {
        var f = LanForm()
        f.name = "Front door"
        f.host = "192.168.1.42"
        f.rtspPort = ""
        f.onvifPort = ""
        XCTAssertTrue(f.problems.isEmpty)
        let input = f.input!
        XCTAssertEqual(input.name, "Front door")
        XCTAssertEqual(input.host, "192.168.1.42")
        XCTAssertEqual(input.rtspPort, 554)
        XCTAssertEqual(input.onvifPort, 80)
        XCTAssertNil(input.username)
        XCTAssertNil(input.password)
        XCTAssertNil(input.mainPath)
        XCTAssertNil(input.subPath)
    }

    func testNameRequired() {
        var f = LanForm()
        f.host = "192.168.1.1"
        XCTAssertTrue(f.problems.contains(.nameRequired))
        XCTAssertNil(f.input)
    }

    func testHostRequiredAndForbiddenChars() {
        var f = LanForm()
        f.name = "Cam"
        XCTAssertTrue(f.problems.contains(.hostRequired))
        f.host = "192.168.1.1@user"
        XCTAssertTrue(f.problems.contains(.hostInvalid))
        f.host = "192.168.1.1/path"
        XCTAssertTrue(f.problems.contains(.hostInvalid))
        f.host = "192.168.1.1?query"
        XCTAssertTrue(f.problems.contains(.hostInvalid))
        f.host = "192.168.1.1#frag"
        XCTAssertTrue(f.problems.contains(.hostInvalid))
        f.host = "192.168.1.1\\sep"
        XCTAssertTrue(f.problems.contains(.hostInvalid))
        f.host = "192.168 .1.1"
        XCTAssertTrue(f.problems.contains(.hostInvalid))
        // Surrounding whitespace is trimmed, not rejected.
        f.host = " 192.168.1.1 "
        XCTAssertTrue(f.problems.isEmpty)
        XCTAssertEqual(f.input?.host, "192.168.1.1")
    }

    func testPortZeroAndNonNumericAreInvalid() {
        var f = LanForm()
        f.name = "Cam"
        f.host = "192.168.1.1"
        f.rtspPort = "0"
        XCTAssertTrue(f.problems.contains(.rtspPortInvalid))
        f.rtspPort = "65536"
        XCTAssertTrue(f.problems.contains(.rtspPortInvalid))
        f.rtspPort = "abc"
        XCTAssertTrue(f.problems.contains(.rtspPortInvalid))
        f.onvifPort = "0"
        XCTAssertTrue(f.problems.contains(.onvifPortInvalid))
    }

    func testEmptyPortMeansDefault() {
        var f = LanForm()
        f.name = "Cam"
        f.host = "192.168.1.1"
        f.rtspPort = ""
        f.onvifPort = ""
        XCTAssertTrue(f.problems.isEmpty)
        XCTAssertEqual(f.input!.rtspPort, 554)
        XCTAssertEqual(f.input!.onvifPort, 80)
    }

    func testOptionalFieldsTrimmed() {
        var f = LanForm()
        f.name = "Cam"
        f.host = "192.168.1.1"
        f.username = "  admin  "
        f.password = "  pass  "
        f.mainPath = "  /stream1  "
        f.subPath = "  /stream2  "
        let input = f.input!
        XCTAssertEqual(input.username, "admin")
        XCTAssertEqual(input.password, "  pass  ", "a password is passed as typed")
        XCTAssertEqual(input.mainPath, "/stream1")
        XCTAssertEqual(input.subPath, "/stream2")
    }

    func testWhitespaceOnlyOptionalBecomesNil() {
        var f = LanForm()
        f.name = "Cam"
        f.host = "192.168.1.1"
        f.username = "   "
        f.mainPath = "   "
        f.subPath = "   "
        let input = f.input!
        XCTAssertNil(input.username)
        XCTAssertNil(input.password)
        XCTAssertNil(input.mainPath)
        XCTAssertNil(input.subPath)
    }

    func testDiscoveryPrefillsHostAndOnvifPort() {
        var f = LanForm()
        f.apply(discoveredHost: "10.0.0.5", onvifPort: 80, name: "Found Cam")
        XCTAssertEqual(f.host, "10.0.0.5")
        XCTAssertEqual(f.onvifPort, "") // default port is empty text
        XCTAssertEqual(f.name, "Found Cam")
    }

    func testDiscoveryDoesNotOverwriteTypedName() {
        var f = LanForm()
        f.name = "My cam"
        f.apply(discoveredHost: "10.0.0.5", onvifPort: 80, name: "Found Cam")
        XCTAssertEqual(f.name, "My cam")
    }
}

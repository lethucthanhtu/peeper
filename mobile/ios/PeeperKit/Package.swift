// swift-tools-version:5.9
import PackageDescription

// Pure logic for the Peeper iOS app: tile states, filters, relative time, LAN form validation and
// the Annex B to AVCC conversion. It has no dependency on the Rust engine or its generated
// bindings, so `xcodebuild test -scheme PeeperKit` runs without building the Rust xcframework.
let package = Package(
    name: "PeeperKit",
    defaultLocalization: "vi",
    platforms: [.iOS(.v16), .macOS(.v13)],
    products: [
        .library(name: "PeeperKit", targets: ["PeeperKit"]),
    ],
    targets: [
        .target(name: "PeeperKit"),
        .testTarget(name: "PeeperKitTests", dependencies: ["PeeperKit"]),
    ]
)

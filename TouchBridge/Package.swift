// swift-tools-version: 6.2
import PackageDescription

// build.sh stages the pinned Marionette packages beside this manifest.
let package = Package(
    name: "TouchBridge",
    platforms: [.macOS(.v26)],
    dependencies: [
        .package(path: "Packages/AppleScreenSharing"),
        .package(path: "Packages/RemoteDesktopCore"),
        .package(path: "Packages/RemoteDesktopTransport"),
        .package(url: "https://github.com/attaswift/BigInt.git",
                 revision: "e07e00fa1fd435143a2dcf8b7eec9a7710b2fdfe")
    ],
    targets: [
        .executableTarget(name: "TouchBridge", dependencies: [
            .product(name: "AppleScreenSharing", package: "AppleScreenSharing"),
            .product(name: "RemoteDesktopCore", package: "RemoteDesktopCore"),
            .product(name: "RemoteDesktopTransport", package: "RemoteDesktopTransport")
        ])
    ]
)

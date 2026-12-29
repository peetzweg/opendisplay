// swift-tools-version: 6.2
import PackageDescription

// Standard direct transport only. Do not pull in SSH, SFTP or OpenSSL.
let package = Package(
    name: "RemoteDesktopTransport", defaultLocalization: "en",
    platforms: [.macOS(.v26)],
    products: [.library(name: "RemoteDesktopTransport", targets: ["RemoteDesktopTransport"])],
    dependencies: [.package(path: "../RemoteDesktopCore")],
    targets: [
        .target(name: "RemoteDesktopTransport", dependencies: [
            .product(name: "RemoteDesktopCore", package: "RemoteDesktopCore")
        ], exclude: ["SSHConnection.swift", "SFTPFileTransfer.swift", "Impairment.swift"],
        resources: [.process("Resources")])
    ]
)

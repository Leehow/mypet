// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "CyberPetShell",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .executable(name: "CyberPetShell", targets: ["CyberPetShell"])
    ],
    targets: [
        .executableTarget(
            name: "CyberPetShell",
            path: "Sources/CyberPetShell",
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("SwiftUI"),
                .linkedFramework("Vision"),
                .linkedFramework("ScreenCaptureKit"),
                .linkedFramework("ApplicationServices"),
                .linkedFramework("CoreGraphics")
            ]
        )
    ]
)

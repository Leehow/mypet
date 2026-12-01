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
            resources: [
                .copy("Resources")
            ],
            linkerSettings: [
                .linkedFramework("Accelerate"),
                .linkedFramework("AppKit"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("CoreMedia"),
                .linkedFramework("SwiftUI"),
                .linkedFramework("Vision"),
                .linkedFramework("ScreenCaptureKit"),
                .linkedFramework("ApplicationServices"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("ServiceManagement")
            ]
        )
    ]
)

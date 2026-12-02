// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "MegiWebViewKit",
    platforms: [.iOS(.v15)],
    products: [
        .library(name: "MegiWebViewKit", targets: ["MegiWebViewKit"]),
    ],
    targets: [
        .binaryTarget(
            name: "MegiWebViewXCFramework",
            path: "MegiWebView.xcframework"
        ),
        .target(
            name: "MegiWebViewKit",
            dependencies: ["MegiWebViewXCFramework"],
            path: "."
        ),
    ]
)

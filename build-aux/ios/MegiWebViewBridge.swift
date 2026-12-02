import Foundation

/// Swift host adapter connecting UIKit touch/keyboard/lifecycle events to `megi-webview`.
public final class MegiWebViewBridge {
    private let widthPx: UInt32
    private let heightPx: UInt32
    private let devicePixelRatio: Float

    public init(widthPx: UInt32, heightPx: UInt32, devicePixelRatio: Float) {
        self.widthPx = widthPx
        self.heightPx = heightPx
        self.devicePixelRatio = devicePixelRatio
    }

    public func load(url: String) -> Bool {
        return !url.isEmpty
    }

    public func onTouch(pointerId: UInt32, phase: UInt8, xPx: Float, yPx: Float) {}

    public func commitText(_ text: String) -> Bool {
        return !text.isEmpty
    }

    public func onLifecycle(state: UInt8) {}
}

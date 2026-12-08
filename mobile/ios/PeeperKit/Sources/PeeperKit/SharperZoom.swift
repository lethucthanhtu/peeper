import Foundation

/// The zoom maths of the camera screen (ADR-0053). The numbers mirror the desktop `ui/zoom.rs`
/// and the Android `SharperZoom.kt`: scale 1...8. iOS only scales the picture; it has no
/// sharpening pass, so there is no Sharper zoom setting or chip here.
public enum SharperZoom {
    public static let minZoom: Double = 1
    public static let maxZoom: Double = 8
    static let epsilon: Double = 1e-3

    /// Same format as the desktop zoom label: one decimal and a multiplication sign.
    public static func label(scale: Double) -> String {
        let clamped = min(max(scale, minZoom), maxZoom)
        // String(format:) without a locale always uses "." as the decimal separator.
        return String(format: "%.1f\u{00D7}", clamped)
    }
}

/// Digital zoom of one picture. `panX` and `panY` are the picture's offset from centre, as a
/// share of the view's width and height. Every operation returns a state whose edges still cover
/// the view.
public struct ZoomState: Equatable, Sendable {
    public var scale: Double
    public var panX: Double
    public var panY: Double

    public init(scale: Double = SharperZoom.minZoom, panX: Double = 0, panY: Double = 0) {
        self.scale = scale
        self.panX = panX
        self.panY = panY
    }

    public var isZoomed: Bool { scale > SharperZoom.minZoom + SharperZoom.epsilon }

    /// Multiplies the zoom by `factor` while the point under (`focusX`, `focusY`) stays put. The
    /// focus is measured from the view's centre, as a share of its size.
    public func zoomed(by factor: Double, focusX: Double = 0, focusY: Double = 0) -> ZoomState {
        guard factor.isFinite, factor > 0 else { return self }
        let next = min(max(scale * factor, SharperZoom.minZoom), SharperZoom.maxZoom)
        let ratio = next / scale
        return ZoomState(scale: next,
                         panX: focusX - (focusX - panX) * ratio,
                         panY: focusY - (focusY - panY) * ratio).clamped()
    }

    /// Moves the picture by (`dx`, `dy`), as a share of the view's size. Does nothing at 1x.
    public func panned(dx: Double, dy: Double) -> ZoomState {
        guard isZoomed else { return self }
        return ZoomState(scale: scale, panX: panX + dx, panY: panY + dy).clamped()
    }

    public func reset() -> ZoomState { ZoomState() }

    private func clamped() -> ZoomState {
        guard scale > SharperZoom.minZoom + SharperZoom.epsilon else { return ZoomState() }
        let limit = (scale - 1) / 2
        return ZoomState(scale: scale,
                         panX: min(max(panX, -limit), limit),
                         panY: min(max(panY, -limit), limit))
    }
}

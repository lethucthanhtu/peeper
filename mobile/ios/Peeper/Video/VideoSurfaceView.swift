import AVFoundation
import SwiftUI
import UIKit

/// Hosts an `AVSampleBufferDisplayLayer` that a `LiveSession` owns, so a restarted stream draws
/// into the same layer and the view never has to be rebuilt.
final class VideoSurfaceUIView: UIView {
    private let videoLayer: AVSampleBufferDisplayLayer

    /// Sharper zoom: when on, a magnified picture is drawn with the highest-quality filter Core
    /// Animation offers for enlarging. Off is the plain bilinear default. There is no public hook
    /// for a Lanczos or sharpening pass on this layer, so this is the best filtering iOS allows
    /// without decoding the frames ourselves.
    var sharperScaling = false {
        didSet {
            guard sharperScaling != oldValue else { return }
            videoLayer.magnificationFilter = sharperScaling ? .trilinear : .linear
        }
    }

    init(layer videoLayer: AVSampleBufferDisplayLayer) {
        self.videoLayer = videoLayer
        super.init(frame: .zero)
        backgroundColor = UIColor(red: 9 / 255, green: 10 / 255, blue: 12 / 255, alpha: 1)
        videoLayer.videoGravity = .resizeAspect
        layer.addSublayer(videoLayer)
        isAccessibilityElement = true
        accessibilityTraits = .image
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        videoLayer.frame = bounds
        CATransaction.commit()
    }
}

struct VideoView: UIViewRepresentable {
    let layer: AVSampleBufferDisplayLayer
    let accessibilityLabel: String
    /// True while the picture is zoomed and Sharper zoom is on.
    var sharper = false

    func makeUIView(context: Context) -> VideoSurfaceUIView {
        let view = VideoSurfaceUIView(layer: layer)
        view.accessibilityLabel = accessibilityLabel
        view.sharperScaling = sharper
        return view
    }

    func updateUIView(_ view: VideoSurfaceUIView, context: Context) {
        view.accessibilityLabel = accessibilityLabel
        view.sharperScaling = sharper
    }
}

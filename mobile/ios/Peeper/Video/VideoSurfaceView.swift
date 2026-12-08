import AVFoundation
import SwiftUI
import UIKit

/// Hosts an `AVSampleBufferDisplayLayer` that a `LiveSession` owns, so a restarted stream draws
/// into the same layer and the view never has to be rebuilt.
final class VideoSurfaceUIView: UIView {
    private let videoLayer: AVSampleBufferDisplayLayer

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

    func makeUIView(context: Context) -> VideoSurfaceUIView {
        let view = VideoSurfaceUIView(layer: layer)
        view.accessibilityLabel = accessibilityLabel
        return view
    }

    func updateUIView(_ view: VideoSurfaceUIView, context: Context) {
        view.accessibilityLabel = accessibilityLabel
    }
}

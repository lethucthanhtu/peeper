import Photos
import UIKit

/// Saves a JPEG into the user's Photos library, asking only for add access.
enum PhotoSaver {
    enum Outcome: Equatable { case saved, failed }

    static func save(_ jpeg: Data) async -> Outcome {
        guard let image = UIImage(data: jpeg) else { return .failed }
        let status = await PHPhotoLibrary.requestAuthorization(for: .addOnly)
        guard status == .authorized || status == .limited else { return .failed }
        do {
            try await PHPhotoLibrary.shared().performChanges {
                PHAssetCreationRequest.creationRequestForAsset(from: image)
            }
            return .saved
        } catch {
            return .failed
        }
    }
}

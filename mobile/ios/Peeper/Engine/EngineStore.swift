import Foundation
import PeeperKit
import SwiftUI

/// Carries engine results (plain value records and arrays) out of a detached task.
private struct Unchecked<T>: @unchecked Sendable {
    let value: T
}

/// The one place that talks to the Rust engine. Engine calls are synchronous and may block on the
/// network, so every one runs in `Task.detached`; results come back to the main actor, which owns
/// the published state. Engine callbacks arrive on engine threads and hop to the main actor too.
@MainActor
final class EngineStore: ObservableObject {
    @Published private(set) var cameras: [CameraRow] = []
    @Published private(set) var notices: [NoticeRow] = []
    @Published private(set) var accounts: [CloudAccountInfo] = []
    @Published private(set) var engineVersion = ""
    /// Set when the engine could not start; the UI then shows it instead of the tabs' content.
    @Published private(set) var startupError: String?
    /// False until the first list load finishes, so the grid shows a spinner, not "No cameras yet".
    @Published private(set) var hasLoaded = false
    /// The last list load failed; the grid shows it with Try again. Cleared by the next success.
    @Published private(set) var refreshError: String?

    private var engine: Engine?
    private var listener: ListenerBridge?

    var unreadCount: Int { NoticeFilters.unreadCount(notices) }

    init() {
        start()
        NotificationCenter.default.addObserver(
            forName: UIApplication.willTerminateNotification, object: nil, queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in self?.engine?.shutdown() }
        }
    }

    /// Starts the engine; on failure `startupError` is set and the UI offers `retryStart()`.
    private func start() {
        do {
            let dir = try Self.dataDirectory()
            try KeychainVault.prepareForInstall(dataDirectory: dir)
            let engine = try Engine(dataDir: dir.path, vault: KeychainVault())
            self.engine = engine
            let bridge = ListenerBridge()
            self.listener = bridge
            bridge.store = self
            engine.setListener(listener: bridge)
            engineVersion = engine.version()
            Task { await refresh() }
        } catch {
            startupError = ErrorText.message(error)
            NSLog("Engine start failed: %@", String(describing: error))
        }
    }

    /// Tries to start the engine again after a startup failure (for example a locked keychain).
    func retryStart() {
        guard engine == nil else { return }
        startupError = nil
        start()
    }

    private static func dataDirectory() throws -> URL {
        let base = try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        let dir = base.appendingPathComponent("Peeper", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    /// Runs an engine call off the main actor.
    private func run<T>(_ work: @escaping @Sendable (Engine) throws -> T) async throws -> T {
        guard let engine else { throw EngineError.Internal(detail: "engine not started") }
        let box = try await Task.detached(priority: .userInitiated) { Unchecked(value: try work(engine)) }.value
        return box.value
    }

    // MARK: Lists

    func refresh() async {
        guard engine != nil else { return }
        do {
            let (cams, items, accts) = try await run { ($0.cameras(), $0.notifications(), $0.cloudAccounts()) }
            cameras = cams.map(\.row)
            notices = items.map(\.row).sorted { $0.at > $1.at }
            accounts = accts
            refreshError = nil
        } catch {
            refreshError = ErrorText.message(error)
            NSLog("Refresh failed: %@", String(describing: error))
        }
        hasLoaded = true
    }

    func camera(id: String) -> CameraRow? { cameras.first { $0.id == id } }

    // MARK: Cameras

    func addLanCamera(_ input: LanInput) async throws -> String {
        let engineInput = input.engineInput
        let id = try await run { try $0.addLanCamera(input: engineInput) }
        await refresh()
        return id
    }

    func discoverLan(timeoutMs: UInt32 = 4000) async -> [DiscoveredCamera] {
        (try? await run { $0.discoverLan(timeoutMs: timeoutMs) }) ?? []
    }

    func removeCamera(id: String) async throws {
        try await run { try $0.removeCamera(id: id) }
        await refresh()
    }

    func renameCamera(id: String, name: String) async throws {
        try await run { try $0.renameCamera(id: id, name: name) }
        await refresh()
    }

    // MARK: Cloud accounts

    func signIn(_ input: CloudSignInInput) async throws -> CloudSignInResult {
        let result = try await run { try $0.signInCloud(input: input) }
        await refresh()
        return result
    }

    func submitCode(challengeId: String, code: String) async throws -> CloudSignInResult {
        let result = try await run { try $0.submitCloudCode(challengeId: challengeId, code: code) }
        await refresh()
        return result
    }

    func removeAccount(id: String) async throws {
        try await run { try $0.removeCloudAccount(accountId: id) }
        await refresh()
    }

    // MARK: Live video, snapshot, PTZ

    func startLive(cameraId: String, quality: LiveQuality, sink: VideoSink) async throws -> LiveStream {
        try await run { try $0.startLive(cameraId: cameraId, quality: quality, sink: sink) }
    }

    func snapshot(cameraId: String) async throws -> Data {
        try await run { try $0.snapshot(cameraId: cameraId) }
    }

    func ptzMove(cameraId: String, pan: Float, tilt: Float, zoom: Float) async {
        _ = try? await run { try $0.ptzMove(cameraId: cameraId, pan: pan, tilt: tilt, zoom: zoom) }
    }

    func ptzStop(cameraId: String) async {
        _ = try? await run { try $0.ptzStop(cameraId: cameraId) }
    }

    // MARK: Notifications

    func markNoticesRead() async {
        notices = notices.map { (item: NoticeRow) -> NoticeRow in
            var row = item
            row.read = true
            return row
        }
        _ = try? await run { $0.markNotificationsRead() }
    }

    // MARK: Engine callbacks (already on the main actor)

    fileprivate func camerasChanged() {
        Task { await refresh() }
    }

    fileprivate func tileStateChanged(cameraId: String, state: TileState) {
        guard let index = cameras.firstIndex(where: { $0.id == cameraId }) else { return }
        cameras[index].state = state.kind
    }

    fileprivate func notificationArrived(_ item: NotificationItem) {
        notices = NoticeFilters.inserting(item.row, into: notices)
    }
}

/// The engine holds its listener strongly and calls it from its own threads, so this object must
/// not own the store: the weak reference avoids a cycle, and each callback hops to the main actor.
private final class ListenerBridge: EngineListener, @unchecked Sendable {
    weak var store: EngineStore?

    func onCamerasChanged() {
        Task { @MainActor [weak store] in store?.camerasChanged() }
    }

    func onTileState(cameraId: String, state: TileState, detail: String?) {
        // `detail` is a diagnostic for logs only; the UI shows the localised state word.
        Task { @MainActor [weak store] in store?.tileStateChanged(cameraId: cameraId, state: state) }
    }

    func onNotification(item: NotificationItem) {
        Task { @MainActor [weak store] in store?.notificationArrived(item) }
    }
}

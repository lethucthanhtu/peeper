import Foundation
import Network
import PeeperKit

/// Asks iOS whether Peeper may use the local network. There is no direct API: a short Bonjour
/// browse waits with the DNS-SD policy error when access is denied. A browse that reaches
/// `.ready` proves nothing (iOS may still deny it a moment later), so only denial is reported.
/// The service type must be listed under NSBonjourServices in project.yml. On first use this
/// also shows the iOS prompt, which adding a LAN camera needs anyway.
enum LocalNetworkProbe {
    /// Returns `.denied` as soon as iOS says so, otherwise `.unknown` after `timeout` seconds.
    static func check(timeout: TimeInterval = 2) async -> LocalNetworkVerdict {
        await withCheckedContinuation { continuation in
            let browser = NWBrowser(for: .bonjour(type: "_peeper._tcp", domain: nil), using: .tcp)
            let queue = DispatchQueue(label: "app.peeper.localnetwork")
            var finished = false
            // Runs on `queue` only, so `finished` needs no lock.
            func finish(_ verdict: LocalNetworkVerdict) {
                guard !finished else { return }
                finished = true
                browser.cancel()
                continuation.resume(returning: verdict)
            }
            browser.stateUpdateHandler = { state in
                switch state {
                case .waiting(let error), .failed(let error):
                    if case .dns(let code) = error {
                        finish(LocalNetworkVerdict.fromBrowseError(code))
                    } else {
                        finish(.unknown)
                    }
                default: break
                }
            }
            browser.start(queue: queue)
            queue.asyncAfter(deadline: .now() + timeout) { finish(.unknown) }
        }
    }
}

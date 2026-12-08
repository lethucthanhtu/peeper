import Foundation
import PeeperKit
import Security

/// The engine's secret store, backed by the iOS Keychain (generic passwords). Secrets never go to
/// `config.toml`; the engine hands each one over under its credential reference (`lan/<uuid>`).
///
/// - Items are `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`: not in backups, not synced to
///   iCloud, readable only while the device is unlocked. The app only runs in the foreground.
/// - The generated `SecretVault` protocol cannot throw, so failures are logged by status code
///   only (never the key's value) and reported to the engine as "no value".
/// - A sideloaded build that is re-signed with a different team ID loses access to items written
///   by the previous signature. The engine then asks for the password again.
final class KeychainVault: SecretVault, @unchecked Sendable {
    private let service: String

    init(service: String = "app.peeper.secrets") {
        self.service = service
    }

    static func prepareForInstall(dataDirectory: URL, service: String = "app.peeper.secrets") throws {
        let marker = dataDirectory.appendingPathComponent("keychain-vault-installed")
        let markerExists = FileManager.default.fileExists(atPath: marker.path)
        let isEmpty = try FileManager.default.contentsOfDirectory(atPath: dataDirectory.path).isEmpty
        if KeychainInstallPolicy.shouldWipeKeychain(
            markerExists: markerExists,
            dataDirectoryIsEmpty: isEmpty
        ) {
            let query: [String: Any] = [
                kSecClass as String: kSecClassGenericPassword,
                kSecAttrService as String: service,
            ]
            let status = SecItemDelete(query as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else {
                throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
            }
        }
        if !markerExists {
            try Data("v1".utf8).write(to: marker, options: .atomic)
        }
    }

    private func baseQuery(_ key: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: key,
        ]
    }

    func get(key: String) -> String? {
        var query = baseQuery(key)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        switch status {
        case errSecSuccess:
            guard let data = result as? Data else { return nil }
            return String(data: data, encoding: .utf8)
        case errSecItemNotFound:
            return nil
        default:
            NSLog("Keychain get failed: %d", Int(status))
            return nil
        }
    }

    func set(key: String, value: String) {
        let data = Data(value.utf8)
        let update = [kSecValueData as String: data]
        var status = SecItemUpdate(baseQuery(key) as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var add = baseQuery(key)
            add[kSecValueData as String] = data
            add[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            status = SecItemAdd(add as CFDictionary, nil)
        }
        if status != errSecSuccess {
            NSLog("Keychain set failed: %d", Int(status))
        }
    }

    func delete(key: String) {
        let status = SecItemDelete(baseQuery(key) as CFDictionary)
        if status != errSecSuccess && status != errSecItemNotFound {
            NSLog("Keychain delete failed: %d", Int(status))
        }
    }
}

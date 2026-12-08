/// Keeps an upgrade with existing app data from being mistaken for a reinstall.
public enum KeychainInstallPolicy {
    public static func shouldWipeKeychain(markerExists: Bool, dataDirectoryIsEmpty: Bool) -> Bool {
        !markerExists && dataDirectoryIsEmpty
    }
}

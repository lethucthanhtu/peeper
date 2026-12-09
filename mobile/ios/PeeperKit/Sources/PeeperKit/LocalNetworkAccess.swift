import Foundation

/// What iOS says about the Local Network permission. iOS has no API to ask directly; the app
/// starts a Bonjour browse and reads the DNS-SD error it gets back. Only a denial is certain.
public enum LocalNetworkVerdict: Equatable, Sendable {
    case denied, unknown

    /// `kDNSServiceErr_PolicyDenied`: the user turned Local Network off for this app.
    public static let policyDeniedCode: Int32 = -65570

    /// Maps the DNS-SD error code of a browse that is waiting. Only the policy error means
    /// denied; any other error says nothing about the permission.
    public static func fromBrowseError(_ code: Int32) -> LocalNetworkVerdict {
        code == policyDeniedCode ? .denied : .unknown
    }
}

//! Words for the sync status of each cloud account and camera (ADR-0084): one line per item that
//! names the account or the step it waits for. Kept out of the big per-language tables.

use super::super::sync_passwords::sign_in_to_sync_in;
use super::super::{Lang, current};
use crate::record_sync::status::{ItemStatus, SignInWhy, Unsupported};

words!(
    /// Title of the folded list of cloud accounts and cameras on the Peeper account page.
    title,
    title_in,
    "Accounts and cameras",
    "Tài khoản và camera"
);

/// The line for one item's status.
pub fn line(status: &ItemStatus) -> String {
    line_in(current(), status)
}

/// Same as [`line`], in a chosen language.
pub fn line_in(lang: Lang, status: &ItemStatus) -> String {
    let en = lang == Lang::En;
    let pick = |e: &str, v: &str| if en { e } else { v }.to_owned();
    match status {
        ItemStatus::Synced => pick("Synced", "Đã đồng bộ"),
        ItemStatus::NeedsPassword => pick(
            "Needs its password on this device",
            "Cần nhập mật khẩu trên thiết bị này",
        ),
        ItemStatus::NeedsSignIn {
            label,
            why: SignInWhy::NotHere,
            ..
        } => sign_in_here_in(lang, label),
        ItemStatus::NeedsSignIn {
            label,
            why: SignInWhy::NotSynced,
            ..
        } => sign_in_to_sync_in(lang, label),
        ItemStatus::NeedsCode(bridge) if en => {
            format!("{bridge} asks for a verification code: open it and sign in")
        }
        ItemStatus::NeedsCode(bridge) => {
            format!("{bridge} cần mã xác minh: hãy mở và đăng nhập")
        }
        ItemStatus::NotShared => pick(
            "Not shared: \"Sync camera passwords\" is off",
            "Không chia sẻ: \"Đồng bộ mật khẩu camera\" đang tắt",
        ),
        ItemStatus::Unsupported(why) => unsupported_in(lang, why),
    }
}

fn sign_in_here_in(lang: Lang, label: &str) -> String {
    match lang {
        Lang::En => format!("Not signed in on this device: sign in to {label}"),
        Lang::Vi => format!("Chưa đăng nhập trên thiết bị này: hãy đăng nhập {label}"),
    }
}

fn unsupported_in(lang: Lang, why: &Unsupported) -> String {
    let en = lang == Lang::En;
    let pick = |e: &str, v: &str| if en { e } else { v }.to_owned();
    match why {
        Unsupported::ConfigUnreadable => pick(
            "Status unknown: the settings file cannot be read",
            "Không rõ trạng thái: không đọc được tệp cài đặt",
        ),
        Unsupported::NotChecked => pick(
            "Checking the accounts and cameras…",
            "Đang kiểm tra tài khoản và camera…",
        ),
        Unsupported::BridgeOff(b) if en => format!("The {b} bridge is off on this device"),
        Unsupported::BridgeOff(b) => format!("Cầu nối {b} đang tắt trên thiết bị này"),
        Unsupported::NoSyncedSignIn(b) if en => format!("{b} sign-ins do not sync"),
        Unsupported::NoSyncedSignIn(b) => format!("Đăng nhập {b} không được đồng bộ"),
        Unsupported::AccountUnknown => pick(
            "No synced record says which account has this camera",
            "Chưa có bản đồng bộ nào cho biết camera này thuộc tài khoản nào",
        ),
        Unsupported::UnknownProvider => pick(
            "This kind of camera does not sync",
            "Loại camera này không đồng bộ",
        ),
    }
}

/// Note on an account row after `rounds` sync rounds in a row sent nothing while it waits.
pub fn anomaly(rounds: u32) -> String {
    anomaly_in(current(), rounds)
}

fn anomaly_in(lang: Lang, rounds: u32) -> String {
    match lang {
        Lang::En => format!("The last {rounds} sync rounds sent nothing while this waits"),
        Lang::Vi => format!("{rounds} lượt đồng bộ gần nhất không gửi gì trong khi mục này chờ"),
    }
}

/// Tile hint for a cloud camera whose account is not signed in on this device.
pub fn open_camera(label: &str) -> String {
    open_camera_in(current(), label)
}

/// Same as [`open_camera`], in a chosen language.
pub fn open_camera_in(lang: Lang, label: &str) -> String {
    match lang {
        Lang::En => format!("Sign in to {label} to open this camera"),
        Lang::Vi => format!("Hãy đăng nhập {label} để mở camera này"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_has_its_own_words_in_both_languages_and_names_its_account() {
        let needs = |why| ItemStatus::NeedsSignIn {
            bridge: "ezviz".into(),
            account_id: "a1".into(),
            label: "Home".into(),
            why,
        };
        let all = [
            ItemStatus::Synced,
            ItemStatus::NeedsPassword,
            needs(SignInWhy::NotHere),
            needs(SignInWhy::NotSynced),
            ItemStatus::NeedsCode("ezviz".into()),
            ItemStatus::NotShared,
            ItemStatus::Unsupported(Unsupported::ConfigUnreadable),
            ItemStatus::Unsupported(Unsupported::NotChecked),
            ItemStatus::Unsupported(Unsupported::BridgeOff("imou".into())),
            ItemStatus::Unsupported(Unsupported::NoSyncedSignIn("imou".into())),
            ItemStatus::Unsupported(Unsupported::AccountUnknown),
            ItemStatus::Unsupported(Unsupported::UnknownProvider),
        ];
        let en: Vec<String> = all.iter().map(|s| line_in(Lang::En, s)).collect();
        for (s, e) in all.iter().zip(&en) {
            let v = line_in(Lang::Vi, s);
            assert!(!e.is_empty() && *e != v, "{s:?}");
        }
        let mut unique = en.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), en.len(), "one line per status");
        assert!(en[2].contains("Home") && en[3].contains("Home"));
        assert_ne!(anomaly_in(Lang::En, 3), anomaly_in(Lang::Vi, 3));
        assert!(open_camera_in(Lang::Vi, "Home").contains("Home"));
        assert_ne!(title_in(Lang::En), title_in(Lang::Vi));
    }
}

//! In-memory notification centre: newest first, capped, with an unread flag. Foreground only
//! (the contract has no background delivery), so nothing is persisted.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use camdeck_core::caps::EventKind;
use camdeck_core::sync::lock;
use camdeck_core::traits::AlarmEvent;

use crate::types::{NotificationItem, NotificationKind};

/// Oldest items are dropped beyond this many.
pub const MAX_NOTIFICATIONS: usize = 200;

/// Coarse kind shown by the shells; every vendor kind folds into one of six.
pub fn notification_kind(kind: &EventKind) -> NotificationKind {
    match kind {
        EventKind::Person | EventKind::Face => NotificationKind::Person,
        EventKind::Motion
        | EventKind::Vehicle
        | EventKind::Pet
        | EventKind::LineCrossing
        | EventKind::Intrusion
        | EventKind::Pir
        | EventKind::SceneChange => NotificationKind::Motion,
        // Speech stays Other: mobile has no analyzer and must not claim a Sound or Person alert.
        EventKind::Sound | EventKind::BabyCry => NotificationKind::Sound,
        EventKind::LowBattery => NotificationKind::LowBattery,
        EventKind::Offline | EventKind::VideoLoss => NotificationKind::Offline,
        _ => NotificationKind::Other,
    }
}

/// Unix seconds, clamped to `i64`; times before the epoch become 0.
pub fn unix_seconds(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The item for an alarm. `camera_name` is looked up by the caller.
pub fn item_from_alarm(alarm: &AlarmEvent, camera_name: String) -> NotificationItem {
    NotificationItem {
        id: alarm.id.to_string(),
        camera_id: alarm.device_id.to_string(),
        camera_name,
        kind: notification_kind(&alarm.kind),
        at: unix_seconds(alarm.at),
        read: false,
        picture: None,
    }
}

#[derive(Default)]
pub struct NotificationStore {
    items: Mutex<Vec<NotificationItem>>,
}

impl NotificationStore {
    /// Adds `item` at the front. An item whose id is already present is ignored (a provider may
    /// replay an event); returns whether it was added.
    pub fn push(&self, item: NotificationItem) -> bool {
        let mut items = lock(&self.items);
        if items.iter().any(|i| i.id == item.id) {
            return false;
        }
        items.insert(0, item);
        items.truncate(MAX_NOTIFICATIONS);
        true
    }

    /// Newest first.
    pub fn list(&self) -> Vec<NotificationItem> {
        lock(&self.items).clone()
    }

    pub fn mark_all_read(&self) {
        for item in lock(&self.items).iter_mut() {
            item.read = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> NotificationItem {
        NotificationItem {
            id: id.into(),
            camera_id: "lan:1".into(),
            camera_name: "Cam".into(),
            kind: NotificationKind::Motion,
            at: 1,
            read: false,
            picture: None,
        }
    }

    #[test]
    fn newest_first_and_deduplicated() {
        let store = NotificationStore::default();
        assert!(store.push(item("a")));
        assert!(store.push(item("b")));
        assert!(!store.push(item("a")));
        let ids: Vec<_> = store.list().into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["b", "a"]);
    }

    #[test]
    fn capped() {
        let store = NotificationStore::default();
        for n in 0..MAX_NOTIFICATIONS + 5 {
            store.push(item(&n.to_string()));
        }
        let list = store.list();
        assert_eq!(list.len(), MAX_NOTIFICATIONS);
        assert_eq!(list[0].id, (MAX_NOTIFICATIONS + 4).to_string());
    }

    #[test]
    fn mark_all_read() {
        let store = NotificationStore::default();
        store.push(item("a"));
        store.mark_all_read();
        assert!(store.list().iter().all(|i| i.read));
    }

    #[test]
    fn kinds_fold_into_the_six_shell_kinds() {
        assert_eq!(
            notification_kind(&EventKind::Person),
            NotificationKind::Person
        );
        assert_eq!(
            notification_kind(&EventKind::Vehicle),
            NotificationKind::Motion
        );
        assert_eq!(
            notification_kind(&EventKind::BabyCry),
            NotificationKind::Sound
        );
        assert_eq!(
            notification_kind(&EventKind::Speech),
            NotificationKind::Other
        );
        assert_eq!(
            notification_kind(&EventKind::LowBattery),
            NotificationKind::LowBattery
        );
        assert_eq!(
            notification_kind(&EventKind::Offline),
            NotificationKind::Offline
        );
        assert_eq!(
            notification_kind(&EventKind::Doorbell),
            NotificationKind::Other
        );
        assert_eq!(
            notification_kind(&EventKind::Other("x".into())),
            NotificationKind::Other
        );
    }

    #[test]
    fn unix_seconds_handles_pre_epoch() {
        assert_eq!(unix_seconds(UNIX_EPOCH), 0);
        assert_eq!(
            unix_seconds(UNIX_EPOCH + std::time::Duration::from_secs(90)),
            90
        );
        assert_eq!(
            unix_seconds(UNIX_EPOCH - std::time::Duration::from_secs(5)),
            0
        );
    }
}

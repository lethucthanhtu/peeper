//! Tests for the real probe. They only read this PC's own numbers.

use super::*;

#[test]
fn the_real_probe_reads_this_pc() {
    let dir = tempfile::tempdir().expect("tempdir");
    let machine = SystemProbe.machine(dir.path()).expect("machine");
    assert!(machine.logical_cpus > 0);
    assert!(machine.total_ram_bytes > 0);
    assert!(machine.free_disk_bytes > 0);
}

#[test]
fn a_folder_that_does_not_exist_yet_counts_through_its_parent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let later = dir.path().join("sitemap").join("build3d");
    let machine = SystemProbe.machine(&later).expect("machine");
    assert!(machine.free_disk_bytes > 0);
}

const GB: u64 = 1_000_000_000;

#[test]
fn installed_memory_counts_over_what_windows_can_see() {
    // An 8 GB laptop whose GPU keeps 600 MB: Windows sees 7.4 GB, 8 GB are installed.
    let installed_kb = 8 * GB / 1024;
    assert_eq!(
        total_ram(Some(installed_kb), Some(7_400_000_000)),
        Some(installed_kb * 1024)
    );
    assert!(total_ram(Some(installed_kb), Some(7_400_000_000)) >= Some(8 * GB));
}

#[test]
fn visible_memory_is_the_fallback_when_installed_memory_is_unknown() {
    assert_eq!(total_ram(None, Some(7 * GB)), Some(7 * GB));
    assert_eq!(total_ram(Some(0), Some(7 * GB)), Some(7 * GB));
    assert_eq!(total_ram(None, None), None);
}

#[test]
fn only_a_present_battery_without_mains_defers_the_build() {
    let laptop_on_battery = PowerStatus {
        ac_line: 0,
        battery_flag: 0,
    };
    let laptop_charging = PowerStatus {
        ac_line: 1,
        battery_flag: 8,
    };
    // A desktop or a VM: no system battery, whatever the AC line says.
    let no_battery = PowerStatus {
        ac_line: 0,
        battery_flag: 128,
    };
    let unknown = PowerStatus {
        ac_line: 0,
        battery_flag: 255,
    };
    let unknown_line = PowerStatus {
        ac_line: 255,
        battery_flag: 2,
    };
    assert!(runs_on_battery(Some(laptop_on_battery)));
    assert!(!runs_on_battery(Some(laptop_charging)));
    assert!(!runs_on_battery(Some(no_battery)));
    assert!(!runs_on_battery(Some(unknown)));
    assert!(!runs_on_battery(Some(unknown_line)));
    assert!(!runs_on_battery(None));
}

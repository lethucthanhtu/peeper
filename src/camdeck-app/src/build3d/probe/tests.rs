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

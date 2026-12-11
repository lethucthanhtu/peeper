//! Tests for the machine gate (synthetic machines only).

use super::*;

const GB: u64 = 1_000_000_000;

fn machine(cpus: u32) -> Machine {
    Machine {
        logical_cpus: cpus,
        total_ram_bytes: 16 * GB,
        free_disk_bytes: 50 * GB,
        on_battery: false,
    }
}

fn ready(cpus: u32) -> Profile {
    match assess(&machine(cpus)) {
        Readiness::Ready(p) => p,
        other => panic!("expected ready, got {other:?}"),
    }
}

#[test]
fn below_minimum_refuses_with_reason() {
    let few_cpus = Machine {
        logical_cpus: 2,
        ..machine(8)
    };
    assert_eq!(
        assess(&few_cpus),
        Readiness::Refused(Refusal::TooFewCpus { have: 2, need: 4 })
    );
    let little_ram = Machine {
        total_ram_bytes: 4 * GB,
        ..machine(8)
    };
    assert_eq!(
        assess(&little_ram),
        Readiness::Refused(Refusal::TooLittleRam {
            have: 4 * GB,
            need: 8 * GB
        })
    );
    let little_disk = Machine {
        free_disk_bytes: GB,
        ..machine(8)
    };
    assert_eq!(
        assess(&little_disk),
        Readiness::Refused(Refusal::TooLittleDisk {
            have: GB,
            need: 3 * GB
        })
    );
}

#[test]
fn low_core_profile_uses_two_threads_half_resolution() {
    let p = ready(4);
    assert_eq!((p.threads, p.resolution), (2, Resolution::Half));
    assert_eq!(ready(6), p);
}

#[test]
fn full_profile_uses_four_threads_full_resolution() {
    let p = ready(8);
    assert_eq!((p.threads, p.resolution), (4, Resolution::Full));
    assert_eq!(
        ready(32),
        p,
        "more cores never raise the helper's cap of four"
    );
}

#[test]
fn cpu_boundaries() {
    assert_eq!(
        assess(&machine(3)),
        Readiness::Refused(Refusal::TooFewCpus { have: 3, need: 4 })
    );
    assert_eq!(
        ready(4).threads,
        2,
        "exactly four cores is allowed, in the low profile"
    );
    assert_eq!(
        ready(7).resolution,
        Resolution::Half,
        "seven is the last low-core count"
    );
    assert_eq!(
        ready(8).resolution,
        Resolution::Full,
        "eight is the first full count"
    );
}

#[test]
fn ram_and_disk_boundaries() {
    let exact = Machine {
        total_ram_bytes: 8 * GB,
        free_disk_bytes: 3 * GB,
        ..machine(8)
    };
    assert!(matches!(assess(&exact), Readiness::Ready(_)));
    let ram_short = Machine {
        total_ram_bytes: 8 * GB - 1,
        ..exact
    };
    assert!(matches!(
        assess(&ram_short),
        Readiness::Refused(Refusal::TooLittleRam { .. })
    ));
    let disk_short = Machine {
        free_disk_bytes: 3 * GB - 1,
        ..exact
    };
    assert!(matches!(
        assess(&disk_short),
        Readiness::Refused(Refusal::TooLittleDisk { .. })
    ));
}

#[test]
fn insufficient_disk_refuses() {
    let m = Machine {
        free_disk_bytes: 2 * GB,
        ..machine(8)
    };
    let Readiness::Refused(why) = assess(&m) else {
        panic!("a PC with 2 GiB free must be refused");
    };
    assert!(why.to_string().contains("free disk space"), "{why}");
}

#[test]
fn battery_defers() {
    let m = Machine {
        on_battery: true,
        ..machine(8)
    };
    assert_eq!(assess(&m), Readiness::Deferred(Deferral::OnBattery));
}

#[test]
fn a_hard_minimum_beats_the_battery() {
    let m = Machine {
        on_battery: true,
        ..machine(2)
    };
    assert!(matches!(assess(&m), Readiness::Refused(_)));
}

#[test]
fn explanations_say_the_2d_map_and_edits_stay() {
    let refusals = [
        Refusal::TooFewCpus { have: 2, need: 4 },
        Refusal::TooLittleRam {
            have: 4 * GB,
            need: 8 * GB,
        },
        Refusal::TooLittleDisk {
            have: GB,
            need: 3 * GB,
        },
    ];
    let mut texts: Vec<String> = refusals.iter().map(ToString::to_string).collect();
    texts.push(Deferral::OnBattery.to_string());
    for text in texts {
        assert!(text.contains("The 2D map stays available"), "{text}");
        assert!(text.contains("edits still work"), "{text}");
    }
}

#[test]
fn explanations_give_the_numbers() {
    let ram = Refusal::TooLittleRam {
        have: 4 * GB + GB / 2,
        need: 8 * GB,
    };
    assert!(ram.to_string().contains("4.5 GB"), "{ram}");
    assert!(ram.to_string().contains("8 GB"), "{ram}");
    let cpus = Refusal::TooFewCpus { have: 2, need: 4 };
    assert!(cpus.to_string().contains("2"), "{cpus}");
    assert!(cpus.to_string().contains("4"), "{cpus}");
}

#[test]
fn a_pc_sold_with_8_gb_is_not_refused() {
    // Windows reports about 7.8 GiB of physical memory on such a PC.
    let sold_8_gb = Machine {
        total_ram_bytes: 7_800 * (1 << 20),
        ..machine(8)
    };
    assert!(matches!(assess(&sold_8_gb), Readiness::Ready(_)));
}

use tb::system::{
    MacMemory, MemoryProbe, ProcessTable, PsTable, free_percent_from_vm_stat, phys_footprint_kb,
};

const VM_STAT_LIVE: &str = "Mach Virtual Memory Statistics: (page size of 16384 bytes)
Pages free:                                     3970.
Pages active:                                 122884.
Pages inactive:                               115744.
Pages speculative:                              6891.
Pages throttled:                                   0.
Pages wired down:                             120429.
Pages purgeable:                                1897.
\"Translation faults\":                     3190317409.
Pages copy-on-write:                        90792713.
Pages zero filled:                        1127771271.
Pages reactivated:                        1052423150.
Pages purged:                               49349173.
File-backed pages:                             78489.
Anonymous pages:                              167030.
Pages stored in compressor:                  1041406.
Pages occupied by compressor:                 117782.
Decompressions:                           1053625467.
Compressions:                             1196278693.
Pageins:                                   141631337.
Pageouts:                                    2082297.
Swapins:                                    18875340.
Swapouts:                                   22212720.
";

const EIGHT_GB: u64 = 8_589_934_592;

#[test]
fn free_percent_counts_app_wired_and_compressed_as_used_and_cache_as_free() {
    assert_eq!(free_percent_from_vm_stat(VM_STAT_LIVE, EIGHT_GB), Some(23));
}

#[test]
fn free_percent_is_none_when_a_needed_line_is_missing() {
    let without_compressor = VM_STAT_LIVE.replace("Pages occupied by compressor", "Pages gone");
    assert_eq!(
        free_percent_from_vm_stat(&without_compressor, EIGHT_GB),
        None
    );
    assert_eq!(free_percent_from_vm_stat("", EIGHT_GB), None);
    assert_eq!(free_percent_from_vm_stat(VM_STAT_LIVE, 0), None);
    let zero_page = VM_STAT_LIVE.replace("page size of 16384", "page size of 0");
    assert_eq!(free_percent_from_vm_stat(&zero_page, EIGHT_GB), None);
}

#[test]
fn free_percent_never_goes_below_zero() {
    let tiny_total = 16384 * 1000;
    assert_eq!(free_percent_from_vm_stat(VM_STAT_LIVE, tiny_total), Some(0));
}

#[cfg(target_os = "macos")]
#[test]
fn footprint_of_this_test_process_is_read_and_a_missing_pid_gives_none() {
    let own = phys_footprint_kb(std::process::id()).expect("own footprint");
    assert!(own > 100, "footprint {own} kB looks wrong");
    assert_eq!(phys_footprint_kb(99_999_999), None);
}

#[cfg(target_os = "macos")]
#[test]
fn process_rows_use_the_footprint_and_fall_back_to_ps_rss() {
    let rows = PsTable.rows().expect("ps rows");
    let own_row = rows
        .iter()
        .find(|row| row.pid == std::process::id())
        .expect("own row");
    let own_footprint = phys_footprint_kb(std::process::id()).expect("own footprint");
    let gap = own_row.rss_kb.abs_diff(own_footprint);
    assert!(
        gap * 10 <= own_footprint,
        "row {} kB, footprint {own_footprint} kB",
        own_row.rss_kb
    );
    assert_eq!(phys_footprint_kb(1), None);
    let launchd = rows.iter().find(|row| row.pid == 1).expect("pid 1 row");
    let ps_rss: u64 = String::from_utf8_lossy(
        &std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", "1"])
            .output()
            .expect("ps")
            .stdout,
    )
    .trim()
    .parse()
    .expect("rss");
    assert!(launchd.rss_kb.abs_diff(ps_rss) * 5 <= ps_rss.max(1000));
}

#[cfg(target_os = "macos")]
#[test]
fn mac_memory_reads_a_real_free_percent() {
    let free = MacMemory.free_percent();
    assert!((1..=99).contains(&free), "free {free}%");
}

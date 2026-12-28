use super::*;

#[test]
fn what_is_left_is_read_as_each_system_says_it() {
    let said = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n\
                Pages free:                               10.\n\
                Pages active:                         900000.\n\
                Pages inactive:                           20.\n\
                Pages speculative:                         3.\n\
                Pages purgeable:                           4.\n";
    assert_eq!(of_vm_stat(said), Some(37 * 16384));
    assert_eq!(of_vm_stat("nothing"), None);
    let new = "MemTotal: 100 kB\nMemFree: 5 kB\nMemAvailable:   40 kB\nCached: 7 kB\n";
    assert_eq!(of_meminfo(new), Some(40 * 1024));
    let old = "MemTotal: 100 kB\nMemFree: 5 kB\nBuffers: 1 kB\nCached: 7 kB\nSwapCached: 9 kB\n";
    assert_eq!(of_meminfo(old), Some(13 * 1024));
    assert_eq!(of_meminfo(""), None);
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    assert!(available().is_some_and(|left| left > 1024 * 1024));
}

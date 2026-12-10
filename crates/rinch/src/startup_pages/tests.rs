use super::*;

const PAGE: usize = 4096;

#[test]
fn a_segment_shrinks_to_whole_pages() {
    assert_eq!(
        releasable(&[(100, 5 * PAGE + 10)], &[], PAGE),
        vec![(PAGE, 5 * PAGE)]
    );
    // Less than a page between two boundaries: nothing.
    assert_eq!(releasable(&[(PAGE + 1, 2 * PAGE + 5)], &[], PAGE), vec![]);
}

#[test]
fn written_ranges_are_cut_out() {
    let seg = [(0, 10 * PAGE)];
    // In the middle: two pieces.
    assert_eq!(
        releasable(&seg, &[(3 * PAGE, 4 * PAGE)], PAGE),
        vec![(0, 3 * PAGE), (4 * PAGE, 10 * PAGE)]
    );
    // Over an edge, and a range that does not touch the segment.
    assert_eq!(
        releasable(&seg, &[(9 * PAGE, 12 * PAGE), (20 * PAGE, 21 * PAGE)], PAGE),
        vec![(0, 9 * PAGE)]
    );
    // Covering it whole.
    assert_eq!(releasable(&seg, &[(0, 10 * PAGE)], PAGE), vec![]);
    // Two written ranges in one segment.
    assert_eq!(
        releasable(&seg, &[(PAGE, 2 * PAGE), (5 * PAGE, 6 * PAGE)], PAGE),
        vec![(0, PAGE), (2 * PAGE, 5 * PAGE), (6 * PAGE, 10 * PAGE)]
    );
}

#[test]
fn the_environment_wins_over_the_apps_choice() {
    assert!(resolve(None, true));
    assert!(!resolve(None, false));
    assert!(!resolve(Some("0"), true));
    assert!(!resolve(Some(" off "), true));
    assert!(resolve(Some("1"), false));
    assert!(resolve(Some(""), true));
    assert!(!resolve(Some("maybe"), false));
}

#[cfg(target_os = "linux")]
mod linux {
    use super::super::imp::parse_written;
    use super::*;

    #[test]
    fn smaps_ranges_with_anonymous_pages_are_written() {
        let smaps = "\
5000-8000 r-xp 00001000 08:01 12 /usr/lib/libfoo.so
Rss:                  12 kB
Anonymous:             0 kB
8000-9000 r--p 00004000 08:01 12 /usr/lib/libfoo.so
Anonymous:             4 kB
9000-a000 rw-p 00005000 08:01 12 /usr/lib/libfoo.so
Anonymous:             0 kB
";
        assert_eq!(parse_written(smaps), vec![(0x8000, 0x9000)]);
    }

    /// The test program's own code: resident before, its pages fewer after,
    /// and the code and its data still right afterwards.
    #[test]
    fn the_programs_code_is_released_and_still_runs() {
        use std::hint::black_box;
        static DATA: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        DATA.store(0x5eed, std::sync::atomic::Ordering::SeqCst);
        let mut table = vec![0u64; 1 << 16];
        for (i, v) in table.iter_mut().enumerate() {
            *v = (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        if super::super::imp::traced() {
            // Under a debugger nothing is released, by design.
            return;
        }
        let released = release_startup_pages();
        assert!(released.advised > 0, "{released:?}");
        assert!(
            released.file_resident_after < released.file_resident_before,
            "{released:?}"
        );
        // Written memory (the heap, a static) is untouched, and code runs.
        assert_eq!(DATA.load(std::sync::atomic::Ordering::SeqCst), 0x5eed);
        for (i, v) in table.iter().enumerate() {
            assert_eq!(*v, black_box(i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        }
        assert_eq!(format!("{:?}", black_box(vec![1, 2])), "[1, 2]");
    }
}

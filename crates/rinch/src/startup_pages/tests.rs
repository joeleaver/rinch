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

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod linux {
    use super::super::imp::parse_written;
    use super::*;
    use std::ffi::c_void;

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
a000-b000 r--p 00006000 08:01 12 /usr/lib/libfoo.so
Anonymous:             0 kB
Swap:                  4 kB
SwapPss:               4 kB
b000-c000 r--p 00007000 08:01 12 /usr/lib/libfoo.so
Anonymous:             4 kB
Swap:                  4 kB
c000-d000 r--p 00008000 08:01 12 /usr/lib/libfoo.so
Anonymous:             0 kB
Swap:                  0 kB
";
        // A private copy counts resident or swapped out, and a mapping
        // with both is listed once.
        assert_eq!(
            parse_written(smaps),
            Some(vec![(0x8000, 0x9000), (0xa000, 0xb000), (0xb000, 0xc000)])
        );
    }

    /// A kernel whose smaps does not say which pages are anonymous: nothing
    /// can be told apart, so nothing is released.
    #[test]
    fn smaps_without_anonymous_counts_says_nothing() {
        let smaps = "\
5000-8000 r-xp 00001000 08:01 12 /usr/lib/libfoo.so
Anonymous:             0 kB
8000-9000 r--p 00004000 08:01 12 /usr/lib/libfoo.so
Rss:                   4 kB
";
        assert_eq!(parse_written(smaps), None);
    }

    /// A page of the program's read-only data that the process wrote (made
    /// writable with `mprotect`, written, made read-only again: what a text
    /// relocation or a breakpoint does to code) keeps what was written,
    /// while the untouched page beside it is released and reads the file's
    /// bytes again.
    #[test]
    fn a_written_page_of_a_read_only_segment_keeps_its_bytes() {
        use std::hint::black_box;
        use std::ptr::{read_volatile, write_volatile};
        const SPAN: usize = 3 * 16384;
        // Immutable and not zero, so it is in the program's read-only data.
        static PAGES: [u8; SPAN] = [0xa5; SPAN];
        if super::super::imp::traced() != Some(false) {
            return;
        }
        // SAFETY: sysconf has no preconditions.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
        assert!(
            page <= SPAN / 3,
            "a {page}-byte page: make SPAN at least three pages"
        );
        let base = black_box(PAGES.as_ptr()) as usize;
        let target = base.div_ceil(page) * page;
        assert!(target + 2 * page <= base + SPAN);
        let program = &super::super::imp::loaded_objects()[0];
        assert!(
            program
                .segments
                .iter()
                .any(|&(s, e)| s <= target && target + 2 * page <= e),
            "the static is not in a never-written segment of the program"
        );
        // SAFETY: `target` is a whole page inside `PAGES`; it is made
        // writable, written through a volatile pointer the compiler cannot
        // see through, and made read-only again. Every read below is
        // volatile too, so nothing assumes the static's bytes.
        unsafe {
            let p = target as *mut c_void;
            assert_eq!(
                libc::mprotect(p, page, libc::PROT_READ | libc::PROT_WRITE),
                0
            );
            write_volatile(target as *mut u8, 0x5a);
            assert_eq!(libc::mprotect(p, page, libc::PROT_READ), 0);
        }
        let released = release_startup_pages();
        assert!(released.advised > 0, "{released:?}");
        // SAFETY: both pages are inside `PAGES`, mapped and readable.
        unsafe {
            assert_eq!(read_volatile(target as *const u8), 0x5a);
            assert_eq!(read_volatile((target + page) as *const u8), 0xa5);
        }
    }

    /// Set in the child process [`the_programs_code_is_released_and_still_runs`]
    /// starts, where the measurement itself runs.
    const ALONE: &str = "RINCH_STARTUP_PAGES_TEST_ALONE";

    /// The test program's own code: resident before, its pages fewer after,
    /// and the code and its data still right afterwards.
    ///
    /// The count is the whole process's `RssFile`, so it runs in a process
    /// of its own: this test binary started again with only this test and
    /// one test thread (#3401). In the parallel harness the other tests'
    /// threads run code, and fault its pages back in, between the two reads,
    /// and the count grew across the release on CI.
    #[test]
    fn the_programs_code_is_released_and_still_runs() {
        if std::env::var_os(ALONE).is_some() {
            released_alone();
            return;
        }
        let name = concat!(
            module_path!(),
            "::the_programs_code_is_released_and_still_runs"
        );
        // The harness filters on the path inside the crate.
        let name = name.split_once("::").map_or(name, |(_, rest)| rest);
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--test-threads=1", "--nocapture"])
            .env(ALONE, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        // A filter that matched nothing also exits successfully: the child
        // must say it ran this one test.
        assert!(
            out.status.success() && stdout.contains("test result: ok. 1 passed"),
            "{}\n--- stdout\n{stdout}\n--- stderr\n{stderr}",
            out.status
        );
    }

    /// [`the_programs_code_is_released_and_still_runs`]'s measurement, in a
    /// process where nothing else runs.
    fn released_alone() {
        use std::hint::black_box;
        static DATA: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        DATA.store(0x5eed, std::sync::atomic::Ordering::SeqCst);
        let mut table = vec![0u64; 1 << 16];
        for (i, v) in table.iter_mut().enumerate() {
            *v = (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        if super::super::imp::traced() != Some(false) {
            // Under a debugger nothing is released, by design.
            return;
        }
        let released = release_startup_pages();
        // Shown in the parent's failure message.
        eprintln!("{released:?}");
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

use super::*;

const MIB: u64 = 1 << 20;

fn anon(start: u64, end: u64, perms: &str) -> Mapping {
    Mapping {
        start,
        end,
        perms: perms.into(),
        path: String::new(),
        t: Totals::default(),
    }
}

#[test]
fn where_an_arena_starts() {
    let b = 5 * ARENA_ALIGN;
    let end = b + ARENA_ALIGN;
    // glibc's header at `b`, saying the heap is read-write to `m.end`.
    let start = |m: &Mapping, next: Option<&Mapping>| {
        arena_start_by(m, next, |at| (at == b).then_some(m.end - b))
    };
    // On the boundary: the arena is the whole mapping.
    let tail = anon(b + MIB, end, "---p");
    assert_eq!(start(&anon(b, b + MIB, "rw-p"), Some(&tail)), Some(b));
    assert_eq!(start(&anon(b, end, "rw-p"), None), Some(b));
    // An anonymous mapping that only starts on a boundary, with no
    // header there or one that disagrees, is not an arena (#3431).
    for header in [Some(0), Some(2 * MIB), None] {
        assert_eq!(
            arena_start_by(&anon(b, b + MIB, "rw-p"), Some(&tail), |_| header),
            None
        );
    }
    assert_eq!(start(&anon(b, b + MIB, "rw-p"), None), None);
    // Two heaps merged, the first read-write to its end: each header
    // must say so.
    let tail2 = anon(end + MIB, end + ARENA_ALIGN, "---p");
    let two = anon(b - MIB, end + MIB, "rw-p");
    let headers = |first: u64| {
        move |at: u64| match at {
            at if at == b => Some(first),
            at if at == end => Some(MIB),
            _ => None,
        }
    };
    assert_eq!(
        arena_start_by(&two, Some(&tail2), headers(ARENA_ALIGN)),
        Some(b)
    );
    // A header at `b` that is not a full heap's: `b..end` is read-write
    // memory that is not that heap, so the arena is the heap at `end`
    // alone, merged with the rest below it (#3438).
    assert_eq!(arena_start_by(&two, Some(&tail2), headers(MIB)), Some(end));
    assert_eq!(arena_start_by(&two, None, headers(ARENA_ALIGN)), None);
    // Merged with a mapping below, and the `---p` tail after it.
    assert_eq!(
        start(&anon(b - 2 * MIB, b + MIB, "rw-p"), Some(&tail)),
        Some(b)
    );
    // A tail merged with what follows the reservation runs past its end.
    let long_tail = anon(b + MIB, end + MIB, "---p");
    assert_eq!(
        start(&anon(b - 2 * MIB, b + MIB, "rw-p"), Some(&long_tail)),
        Some(b)
    );
    // The right layout, but a header that disagrees (or none): not an arena.
    for header in [Some(2 * MIB), None] {
        assert_eq!(
            arena_start_by(&anon(b - 2 * MIB, b + MIB, "rw-p"), Some(&tail), |_| header),
            None
        );
    }
    // Merged with an anonymous mapping below that itself crosses a
    // boundary (#3438): no heap's header is at the first boundary, so the
    // arena starts at the one whose header matches, and the run of full
    // heaps under it, not at the first.
    let below = b - ARENA_ALIGN;
    for junk in [None, Some(0), Some(7 * MIB)] {
        let headers = |at: u64| if at == b { Some(MIB) } else { junk };
        assert_eq!(
            arena_start_by(&anon(below - MIB, b + MIB, "rw-p"), Some(&tail), headers),
            Some(b)
        );
    }
    let three = anon(below - ARENA_ALIGN - MIB, end + MIB, "rw-p");
    let headers = |at: u64| match at {
        at if at == end => Some(MIB),
        at if at == b => Some(ARENA_ALIGN),
        _ => None,
    };
    assert_eq!(arena_start_by(&three, Some(&tail2), headers), Some(b));
    // The walk down stops at the mapping's lowest boundary, even when the
    // header below it says a full heap: that heap is a mapping of its own.
    let full = |at: u64| {
        if at == b || at == b - ARENA_ALIGN {
            Some(ARENA_ALIGN)
        } else {
            None
        }
    };
    assert_eq!(
        arena_start_by(&anon(b - MIB, end, "rw-p"), None, full),
        Some(b)
    );
    // A boundary at address 0 is checked without underflowing.
    assert_eq!(
        arena_start_by(&anon(0, ARENA_ALIGN, "rw-p"), None, |at| (at == 0)
            .then_some(ARENA_ALIGN)),
        Some(0)
    );
    // A full arena, read-write to the reservation's end.
    assert_eq!(start(&anon(b - MIB, end, "rw-p"), None), Some(b));
    // Holding a boundary is not enough: the tail must reach the end.
    let short_tail = anon(b + MIB, end - MIB, "---p");
    assert_eq!(
        start(&anon(b - MIB, b + MIB, "rw-p"), Some(&short_tail)),
        None
    );
    assert_eq!(start(&anon(b - MIB, b + MIB, "rw-p"), None), None);
    // No boundary inside, a reservation, a file.
    assert_eq!(start(&anon(b + MIB, b + 2 * MIB, "rw-p"), None), None);
    assert_eq!(start(&anon(b, end, "---p"), None), None);
    let file = Mapping {
        path: "/usr/lib/libc.so.6".into(),
        ..anon(b, b + MIB, "r--p")
    };
    assert_eq!(start(&file, None), None);
}

/// The `heap_info` offset against real glibc: a thread's allocation
/// lies in its arena's heap, whose header says how far the heap is
/// read-write, which is where smaps says its read-write part ends. The
/// heap is grown and freed first, so glibc shrinks its `size` below its
/// `mprotect_size` and reading the wrong field fails.
#[test]
fn heap_info_of_a_real_arena() {
    std::thread::spawn(|| {
        let grown: Vec<Vec<u8>> = (0..64).map(|_| vec![1u8; 32 << 10]).collect();
        drop(grown);
        let v = vec![1u8; 4096];
        let at = v.as_ptr() as u64;
        let boundary = at - at % ARENA_ALIGN;
        let maps = mappings();
        let m = maps
            .iter()
            .find(|m| m.start <= at && at < m.end)
            .expect("the allocation is mapped");
        assert!(m.perms.starts_with("rw"), "{}", m.perms);
        assert_eq!(heap_mprotect_size(boundary), Some(m.end - boundary));
        drop(v);
    })
    .join()
    .unwrap();
}

/// Set in the child process [`arenas_against_malloc_info_and_a_merged_mapping`]
/// starts, where the comparison itself runs.
const ALONE: &str = "MEM_PROBE_ARENAS_TEST_ALONE";

/// The arena class against glibc's own count, and an arena-shaped
/// reservation whose read-write part the kernel merged with a page below
/// the boundary.
///
/// Both counts are the whole process's, so it runs in a process of its
/// own: this test binary started again with only this test and one test
/// thread (#3431, as #3401 did). In the parallel harness the other tests'
/// threads grow arenas and map memory between the reads.
#[test]
fn arenas_against_malloc_info_and_a_merged_mapping() {
    if std::env::var_os(ALONE).is_some() {
        arenas_alone();
        return;
    }
    let name = concat!(
        module_path!(),
        "::arenas_against_malloc_info_and_a_merged_mapping"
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

/// [`arenas_against_malloc_info_and_a_merged_mapping`]'s comparison, in a
/// process where nothing else runs.
fn arenas_alone() {
    // Threads that allocate get arenas of their own; arenas outlive them.
    let threads: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(|| {
                let v: Vec<Box<[u8; 4096]>> = (0..64).map(|_| Box::new([1; 4096])).collect();
                v.len()
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    // Nothing else allocates in this process, but the reads do, in this
    // thread's own arena: the smaps text can pass glibc's dynamic mmap
    // threshold once one read has freed it, and grow the heap during the
    // next. Take a pair that the same arenas bracket; once the heap has
    // room for a read, the next pair is one.
    let (classed, mapped) = (0..5)
        .find_map(|_| {
            let before = malloc_arenas();
            let classed = breakdown().sum("arena").size;
            let after = malloc_arenas();
            let mapped = secondary_mapped_kib(&after);
            (before.len() == after.len() && secondary_mapped_kib(&before) == mapped)
                .then_some((classed, mapped))
        })
        .expect("glibc's arenas changed across every smaps read");
    assert!(mapped > 0, "no secondary arena to compare");
    assert_eq!(classed, mapped, "arena KiB: smaps against malloc_info");

    // A reservation laid out as glibc lays out an arena, with one page
    // below the boundary made read-write as well: mprotect leaves the
    // two parts of one mapping with the same flags, so they merge.
    // Room for two boundaries with a full reservation above the second.
    let reserve = 4 * ARENA_ALIGN;
    // SAFETY: a fresh anonymous reservation of this process, unmapped
    // below; only the parts made read-write are touched.
    let base = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            reserve as libc::size_t,
            libc::PROT_NONE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
            -1,
            0,
        )
    };
    assert_ne!(base, libc::MAP_FAILED);
    // Two pages in, so the mapping below the boundary does not start
    // at the reservation's own start.
    let boundary = (base as u64 + 2 * PAGE).next_multiple_of(ARENA_ALIGN);
    let low = boundary - PAGE;
    let used = MIB;
    let header = (boundary + MPROTECT_SIZE_OFFSET) as *mut u64;
    // SAFETY: `low..boundary + used` lies inside the reservation.
    unsafe {
        assert_eq!(
            libc::mprotect(
                low as *mut libc::c_void,
                (PAGE + used) as libc::size_t,
                libc::PROT_READ | libc::PROT_WRITE,
            ),
            0
        );
        std::ptr::write_bytes(low as *mut u8, 1, (PAGE + used) as usize);
    }
    let maps = mappings();
    let i = maps
        .iter()
        .position(|m| m.start == low)
        .expect("the read-write part is one mapping from below the boundary");
    let m = &maps[i];
    assert_eq!(m.end, boundary + used);
    assert_ne!(low, base as u64);
    // Without glibc's header it is a reservation, not an arena; with
    // one, read back through `/proc/self/mem`, it is.
    assert_eq!(arena_start(m, maps.get(i + 1)), None);
    // SAFETY: the header lies in the read-write part, written above.
    unsafe { header.write(used) };
    assert_eq!(arena_start(m, maps.get(i + 1)), Some(boundary));
    let (arena, rest) = split_at(m, boundary);
    assert_eq!((arena.size, arena.rss), (used / 1024, used / 1024));
    assert_eq!((rest.size, rest.rss), (PAGE / 1024, PAGE / 1024));

    // A read-write page that only starts on the next boundary, as the
    // kernel places other anonymous mappings (#3431): no header, so no
    // arena, though the layout is an arena's.
    let next = boundary + ARENA_ALIGN;
    // SAFETY: `next..next + PAGE` lies inside the reservation.
    unsafe {
        assert_eq!(
            libc::mprotect(
                next as *mut libc::c_void,
                PAGE as libc::size_t,
                libc::PROT_READ | libc::PROT_WRITE,
            ),
            0
        );
        std::ptr::write_bytes(next as *mut u8, 1, PAGE as usize);
    }
    let maps = mappings();
    let i = maps
        .iter()
        .position(|m| m.start == next)
        .expect("the page on the next boundary is a mapping of its own");
    assert_eq!(maps[i].end, next + PAGE);
    assert_eq!(arena_start(&maps[i], maps.get(i + 1)), None);
    // With a header saying so, the same page is an arena: the header is
    // what decided it.
    // SAFETY: the header lies in the read-write page, written above.
    unsafe { ((next + MPROTECT_SIZE_OFFSET) as *mut u64).write(PAGE) };
    assert_eq!(arena_start(&maps[i], maps.get(i + 1)), Some(next));
    // SAFETY: the reservation mapped above, no longer used.
    unsafe { libc::munmap(base, reserve as libc::size_t) };
}

#[test]
fn the_classes_sum_to_every_mapping() {
    // One snapshot: the other tests map and unmap as this one runs.
    let maps = mappings();
    let total = maps.iter().fold(Totals::default(), |mut t, m| {
        t.add(&m.t);
        t
    });
    let b = breakdown_of(&maps);
    for name in b.classes.keys() {
        assert!(
            name.starts_with("file:") || CLASSES.iter().any(|c| name.starts_with(c)),
            "{name} is in no class the JSON prints"
        );
    }
    let mut printed = b.sum("file:");
    for c in CLASSES {
        printed.add(&b.sum(c));
    }
    assert_eq!(printed.size, total.size);
    assert_eq!(printed.mappings, total.mappings);
}

#[test]
fn attributes_from_malloc_info() {
    assert_eq!(
        attr("<total type=\"rest\" count=\"3\" size=\"40960\"/>", "size"),
        40960
    );
    assert_eq!(
        attr("<system type=\"current\" size=\"135168\"/>", "size"),
        135168
    );
    assert_eq!(attr("<x/>", "size"), 0);
}

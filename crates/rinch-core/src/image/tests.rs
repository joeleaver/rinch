use super::*;

/// Every backend that installed a releaser hears the call.
#[test]
fn releasing_unused_images_reaches_every_backend() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static FIRST: AtomicUsize = AtomicUsize::new(0);
    static SECOND: AtomicUsize = AtomicUsize::new(0);
    add_image_releaser(|| {
        FIRST.fetch_add(1, Ordering::SeqCst);
    });
    add_image_releaser(|| {
        SECOND.fetch_add(1, Ordering::SeqCst);
    });
    release_unused_images();
    // At least: another test of this program may call it too.
    assert!(FIRST.load(Ordering::SeqCst) >= 1);
    assert!(SECOND.load(Ordering::SeqCst) >= 1);
}

#[test]
fn a_scheme_is_what_precedes_the_colon_and_a_drive_letter_is_not_one() {
    assert_eq!(scheme_of("pimble-blob:a/b").as_deref(), Some("pimble-blob"));
    assert_eq!(scheme_of("HTTPS://x/y.png").as_deref(), Some("https"));
    assert_eq!(scheme_of("a+b.c-d:x").as_deref(), Some("a+b.c-d"));
    assert_eq!(scheme_of("C:\\pictures\\a.png"), None);
    assert_eq!(scheme_of("pictures/a.png"), None);
    assert_eq!(scheme_of("pictures/a:b.png"), None);
    assert_eq!(scheme_of("1x:y"), None);
    assert_eq!(scheme_of(":y"), None);
}

#[test]
fn a_registered_scheme_answers_for_its_sources_only_and_can_be_replaced() {
    register_image_scheme("core-test-a", |src: &str| {
        ImageLoadResult::Failed(format!("first {src}"))
    });
    let failure = |src: &str| match image_scheme_loader(src)?.load(src) {
        ImageLoadResult::Failed(e) => Some(e),
        _ => None,
    };
    assert_eq!(
        failure("core-test-a:1").as_deref(),
        Some("first core-test-a:1")
    );
    assert_eq!(
        failure("CORE-TEST-A:1").as_deref(),
        Some("first CORE-TEST-A:1"),
        "a scheme is case-insensitive, and the loader sees the source as spelled"
    );
    assert!(image_scheme_loader("core-test-other:1").is_none());
    assert!(
        image_scheme_loader("core-test-a").is_none(),
        "no colon, no scheme"
    );

    register_image_scheme("Core-Test-A", |_: &str| {
        ImageLoadResult::Failed("second".into())
    });
    assert_eq!(failure("core-test-a:1").as_deref(), Some("second"));

    assert!(unregister_image_scheme("core-test-a"));
    assert!(!unregister_image_scheme("core-test-a"));
    assert!(image_scheme_loader("core-test-a:1").is_none());
}

#[test]
#[should_panic(expected = "`DATA` is not a URL scheme an app can load images for")]
fn the_data_scheme_cannot_be_registered() {
    register_image_scheme("DATA", |_: &str| ImageLoadResult::Failed(String::new()));
}

#[test]
#[should_panic(expected = "not a URL scheme")]
fn a_name_with_a_colon_in_it_is_not_registered_as_its_first_part() {
    // `my:app` would otherwise be read as the scheme `my`.
    register_image_scheme("core-test-my:app", |_: &str| {
        ImageLoadResult::Failed(String::new())
    });
}

#[test]
fn unregistering_reads_the_name_as_registering_does() {
    register_image_scheme("core-test-un", |_: &str| {
        ImageLoadResult::Failed(String::new())
    });
    assert!(
        !unregister_image_scheme("core-test-un:"),
        "a trailing colon is not the registered name"
    );
    assert!(image_scheme_loader("core-test-un:1").is_some());
    assert!(unregister_image_scheme("CORE-TEST-UN"), "any case");
    assert!(image_scheme_loader("core-test-un:1").is_none());
    assert!(!unregister_image_scheme("c"));
    assert!(!unregister_image_scheme("data"));
}

#[test]
#[should_panic(expected = "not a URL scheme")]
fn registering_something_that_is_not_a_scheme_panics() {
    register_image_scheme("c", |_: &str| ImageLoadResult::Failed(String::new()));
}

#[test]
fn check_rgba_refuses_a_wrong_length_an_empty_image_and_one_past_the_limit() {
    assert_eq!(check_rgba(3, 2, 24), Ok(()));
    assert_eq!(
        check_rgba(3, 2, 23),
        Err(DecodedImageError::WrongLength {
            expected: 24,
            actual: 23
        })
    );
    assert_eq!(
        check_rgba(0, 2, 0),
        Err(DecodedImageError::Empty {
            width: 0,
            height: 2
        })
    );
    // 8192 x 16384 x 4 is exactly 512 MiB: allowed. One row more is not,
    // whatever the buffer holds (it is checked before the length).
    assert_eq!(
        check_rgba(8192, 16384, 0),
        Err(DecodedImageError::WrongLength {
            expected: MAX_DECODED_IMAGE_BYTES,
            actual: 0
        })
    );
    assert_eq!(
        check_rgba(8192, 16385, 0),
        Err(DecodedImageError::TooLarge {
            width: 8192,
            height: 16385
        })
    );
    assert_eq!(
        check_rgba(u32::MAX, u32::MAX, 0),
        Err(DecodedImageError::TooLarge {
            width: u32::MAX,
            height: u32::MAX
        }),
        "no overflow"
    );
}

/// The tests that read or take over the built-in `rinch-image` scheme,
/// which is process-wide, run one at a time.
static RGBA_SCHEME_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn an_app_loader_for_the_rgba_scheme_takes_it_over() {
    let _alone = RGBA_SCHEME_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let src = rgba_src("core-test-taken");
    assert!(is_unregistered_rgba(&src), "control: the registry answers");
    register_image_scheme("RINCH-IMAGE", |_: &str| {
        ImageLoadResult::Failed("the app's".into())
    });
    assert!(
        !is_unregistered_rgba(&src),
        "the app's loader answers now: its failure is an ordinary one"
    );
    match image_scheme_loader(&src).unwrap().load(&src) {
        ImageLoadResult::Failed(e) => assert_eq!(e, "the app's"),
        _ => panic!("expected the app's loader"),
    }
    assert!(unregister_image_scheme("rinch-image"));
    assert!(is_unregistered_rgba(&src), "the registry answers again");
}

#[test]
fn a_registered_rgba_picture_is_answered_by_the_built_in_scheme() {
    let _alone = RGBA_SCHEME_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let pixels: Arc<[u8]> = Arc::from(vec![1u8, 2, 3, 4, 5, 6, 7, 8]);
    let src = register_rgba("core-test-pic", 2, 1, pixels.clone()).expect("valid");
    assert_eq!(src, "rinch-image:core-test-pic");
    assert!(!is_unregistered_rgba(&src));
    match image_scheme_loader("RINCH-IMAGE:core-test-pic")
        .expect("built in")
        .load("RINCH-IMAGE:core-test-pic")
    {
        ImageLoadResult::Decoded {
            width,
            height,
            rgba,
        } => {
            assert_eq!((width, height), (2, 1));
            assert!(Arc::ptr_eq(&rgba, &pixels), "shared, not copied");
        }
        _ => panic!("expected the pixels"),
    }
    assert_eq!(
        register_rgba("core-test-pic", 2, 2, pixels.clone()),
        Err(DecodedImageError::WrongLength {
            expected: 16,
            actual: 8
        }),
    );
    assert!(
        matches!(
            image_scheme_loader(&src).unwrap().load(&src),
            ImageLoadResult::Decoded {
                width: 2,
                height: 1,
                ..
            }
        ),
        "a refused registration changes nothing"
    );
    assert!(unregister_rgba("core-test-pic"));
    assert!(!unregister_rgba("core-test-pic"));
    assert!(is_unregistered_rgba(&src));
    assert!(matches!(
        image_scheme_loader(&src).unwrap().load(&src),
        ImageLoadResult::Failed(_)
    ));
    assert!(!is_unregistered_rgba("other:core-test-pic"));
}

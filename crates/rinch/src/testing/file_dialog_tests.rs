//! A file dialog leaves the app running (#3146): the click that opens it
//! returns, timers fire and the document repaints while it is up, the window
//! ignores input until it closes, and the answer reaches the app once.
//!
//! Before #3146 `FilePicker::open` ran rfd's blocking dialog inside the
//! click: nothing else happened until it closed.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::reactive::Signal;
use rinch_macros::rsx;

use crate as rinch;
use crate::dialogs::FileDialogKind;
use crate::file::{FileAnswer, FilePicker, save_bytes};
use crate::testing::TestApp;

type Picked = Rc<RefCell<Vec<Vec<String>>>>;

/// A file of this crate, for a dialog to answer with: a picked path must
/// exist to be read.
fn a_file() -> PathBuf {
    rinch_core::test_program::manifest_dir().join("Cargo.toml")
}

fn record(picked: &Picked) -> impl FnOnce(Vec<rinch_core::file::LocalFile>) + 'static {
    let picked = picked.clone();
    move |files| {
        let names = files.iter().map(|f| f.name().to_string()).collect();
        picked.borrow_mut().push(names);
    }
}

#[test]
fn the_loop_runs_while_a_picker_is_open_and_its_answer_arrives_once() {
    let picked: Picked = Rc::default();
    let ticks = Signal::new(0u32);
    let clicks = Signal::new(0u32);
    let p = picked.clone();
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| -> NodeHandle {
        rsx! {
            div {
                button {
                    id: "open",
                    style: "display: block; width: 100px; height: 30px",
                    onclick: move || {
                        clicks.update(|n| *n += 1);
                        FilePicker::new()
                            .set_title("Pick a manifest")
                            .add_filter("TOML", &["toml"])
                            .open(record(&p));
                        // Fires only if the loop goes on with the dialog up.
                        rinch_core::timer::set_timeout(100, move || ticks.set(1));
                    },
                    "Open"
                }
                p { id: "ticks", {|| ticks.get().to_string()} }
            }
        }
    });

    app.click_on("#open");
    assert_eq!(clicks.get(), 1);
    let mut dialogs = app.take_file_dialogs();
    assert_eq!(dialogs.len(), 1, "one dialog, opened by the click");
    let dialog = dialogs.pop().unwrap();
    assert_eq!(dialog.kind(), FileDialogKind::PickFile);
    assert_eq!(dialog.title(), Some("Pick a manifest"));
    assert_eq!(
        dialog.filters(),
        &[("TOML".to_string(), vec!["toml".to_string()])]
    );

    // The loop goes on: the timer fires and the document repaints.
    app.advance_time(Duration::from_millis(150));
    assert_eq!(app.text("#ticks"), "1");
    assert!(picked.borrow().is_empty(), "not answered yet");

    // The window ignores input while the dialog is up.
    app.click_on("#open");
    app.press_key("Enter");
    assert_eq!(clicks.get(), 1, "input waits for the dialog");
    assert!(app.take_file_dialogs().is_empty());

    dialog.answer([a_file()]);
    app.settle();
    assert_eq!(*picked.borrow(), vec![vec!["Cargo.toml".to_string()]]);
    app.settle();
    assert_eq!(picked.borrow().len(), 1, "delivered once");

    // Input is back.
    app.click_on("#open");
    assert_eq!(clicks.get(), 2);
    app.take_file_dialogs().pop().unwrap().cancel();
    app.settle();
    assert_eq!(picked.borrow().len(), 2);
    assert!(picked.borrow()[1].is_empty(), "cancelled: no files");
}

/// Opens a picker as it renders, as a component that asks on mount does.
fn asks_on_mount(__scope: &mut RenderScope, picked: &Picked) -> NodeHandle {
    FilePicker::new().open(record(picked));
    __scope.create_element("span")
}

#[test]
fn an_unmounted_asker_gets_no_answer_and_the_window_gets_its_input_back() {
    let picked: Picked = Rc::default();
    let shown = Signal::new(true);
    let clicks = Signal::new(0u32);
    let p = picked.clone();
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| -> NodeHandle {
        rsx! {
            div {
                button {
                    id: "count",
                    style: "display: block; width: 100px; height: 30px",
                    onclick: move || clicks.update(|n| *n += 1),
                    "Count"
                }
                if shown.get() {
                    { asks_on_mount(__scope, &p) }
                }
            }
        }
    });
    let dialog = app.take_file_dialogs().pop().expect("asked on mount");
    shown.set(false);
    app.settle();

    // The dialog stays up until it closes, and its window waits for it.
    app.click_on("#count");
    assert_eq!(clicks.get(), 0);

    dialog.answer([a_file()]);
    app.settle();
    assert!(picked.borrow().is_empty(), "its asker is gone");
    app.click_on("#count");
    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_dialog_dropped_by_the_test_is_cancelled() {
    let picked: Picked = Rc::default();
    let p = picked.clone();
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| -> NodeHandle {
        rinch_core::reactive::unowned(|| FilePicker::new().multiple(true).open(record(&p)));
        __scope.create_element("div")
    });
    let dialogs = app.take_file_dialogs();
    assert_eq!(dialogs[0].kind(), FileDialogKind::PickFiles);
    drop(dialogs);
    app.settle();
    assert_eq!(*picked.borrow(), vec![Vec::<String>::new()]);
}

/// A touchpad gesture's `ScrollGesture` goes through while a dialog is up
/// (its `Ended` must reach the app), but the wheel after it is dropped: the
/// source it named must not be taken for the next wheel's once the dialog
/// closes (#3658). A plain pixel wheel then settles 150 ms after it stops;
/// read as a finger's, it would wait for the finger's lost end (500 ms).
#[test]
fn a_gesture_whose_wheel_a_dialog_dropped_names_no_later_wheel() {
    use rinch_platform::{PlatformEvent, ScrollGesturePhase, ScrollGestureSource};
    let picked: Picked = Rc::default();
    let p = picked.clone();
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| -> NodeHandle {
        rsx! {
            div {
                button {
                    id: "open",
                    style: "display: block; width: 100px; height: 30px",
                    onclick: move || FilePicker::new().open(record(&p)),
                    "Open"
                }
                div {
                    id: "s",
                    style: "width: 200px; height: 100px; overflow-y: scroll; scroll-snap-type: y mandatory",
                    div { style: "height: 100px; scroll-snap-align: start" }
                    div { style: "height: 100px; scroll-snap-align: start" }
                    div { style: "height: 100px; scroll-snap-align: start" }
                }
            }
        }
    });
    app.click_on("#open");
    let dialog = app.take_file_dialogs().pop().expect("opened");
    let (x, y) = (50.0, 80.0);
    app.send(PlatformEvent::ScrollGesture {
        x,
        y,
        source: ScrollGestureSource::Finger,
        phase: ScrollGesturePhase::Started,
    });
    app.send(PlatformEvent::MouseWheel {
        x,
        y,
        delta_x: 0.0,
        delta_y: -10.0,
    });
    dialog.cancel();
    app.settle();
    assert_eq!(app.handle("#s").scroll_top(), 0.0, "the wheel was dropped");

    app.wheel(x, y, 0.0, 70.0);
    assert_eq!(app.handle("#s").scroll_top(), 70.0);
    // 450 ms of frames: the settle (due at 150 ms) has glided home, where
    // a finger's would not have begun.
    for _ in 0..28 {
        app.advance_time(Duration::from_millis(16));
    }
    assert_eq!(
        app.handle("#s").scroll_top(),
        100.0,
        "the plain wheel waited as a finger's would"
    );
}

/// Opens a dialog with `ask` as the app mounts, and hands it to `close`.
fn answered(ask: impl Fn() + 'static, close: impl FnOnce(crate::testing::FileDialog)) -> TestApp {
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| -> NodeHandle {
        ask();
        __scope.create_element("div")
    });
    close(app.take_file_dialogs().pop().expect("one dialog"));
    app
}

#[test]
fn try_open_tells_chosen_cancelled_and_failed_apart() {
    let ask = |answers: &Rc<RefCell<Vec<String>>>| {
        let answers = answers.clone();
        move || {
            let answers = answers.clone();
            FilePicker::new().try_open(move |answer| {
                answers.borrow_mut().push(match answer {
                    FileAnswer::Chosen(files) => files[0].name().to_string(),
                    FileAnswer::Cancelled => "cancelled".into(),
                    FileAnswer::Failed(_) => "failed".into(),
                });
            });
        }
    };
    let answers = Rc::default();
    answered(ask(&answers), |dialog| dialog.answer([a_file()])).settle();
    answered(ask(&answers), |dialog| dialog.cancel()).settle();
    answered(ask(&answers), |dialog| dialog.answer(["/no/such/file"])).settle();
    assert_eq!(*answers.borrow(), ["Cargo.toml", "cancelled", "failed"]);
}

#[test]
fn save_bytes_writes_where_the_user_says_and_answers_once() {
    let folder = std::env::temp_dir().join(format!("rinch-save-bytes-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let ask = |answers: &Rc<RefCell<Vec<String>>>| {
        let answers = answers.clone();
        move || {
            let answers = answers.clone();
            save_bytes("notes.txt", b"hello".to_vec(), move |answer| {
                answers.borrow_mut().push(match answer {
                    FileAnswer::Chosen(()) => "saved".into(),
                    FileAnswer::Cancelled => "cancelled".into(),
                    FileAnswer::Failed(_) => "failed".into(),
                });
            });
        }
    };
    // The write is on a thread: settle until it has answered.
    let settle = |mut app: TestApp, answers: &Rc<RefCell<Vec<String>>>, count: usize| {
        let start = std::time::Instant::now();
        while answers.borrow().len() < count && start.elapsed() < Duration::from_secs(10) {
            app.settle();
            std::thread::sleep(Duration::from_millis(5));
        }
        app.settle();
    };
    let answers = Rc::default();
    let path = folder.join("mine.txt");
    let app = answered(ask(&answers), |dialog| {
        assert_eq!(dialog.kind(), FileDialogKind::SaveFile);
        assert_eq!(dialog.file_name(), Some("notes.txt"));
        dialog.answer([path.clone()]);
    });
    settle(app, &answers, 1);
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    settle(
        answered(ask(&answers), |dialog| dialog.cancel()),
        &answers,
        2,
    );
    let nowhere = folder.join("missing").join("mine.txt");
    settle(
        answered(ask(&answers), |dialog| dialog.answer([nowhere])),
        &answers,
        3,
    );
    assert_eq!(*answers.borrow(), ["saved", "cancelled", "failed"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

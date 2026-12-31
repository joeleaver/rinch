//! File dialogs on iOS: `UIDocumentPickerViewController`, for `FilePicker` and
//! `save_bytes`.
//!
//! Everything UIKit runs in blocks on the main queue, never inside the call
//! that asks: that call is inside winit's event handler, which UIKit's
//! callbacks (the app going inactive, a layout) may not enter again.
//!
//! **One answer.** A [`Session`] holds the [`Reply`], which answers once by
//! its type. The delegate holds the session and the picker holds the delegate,
//! so a picker that goes away unanswered, whatever took it down, answers
//! "cancelled" as it is freed.
//!
//! **Copies.** The picker is asked for copies (`asCopy`): iOS downloads a file
//! that is in iCloud only, and puts the copy in the app's own temporary
//! folder. So no security scope is held, and the copy is the app's to delete.

use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dispatch2::{DispatchQueue, DispatchTime, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_ui_kit::{
    UIAdaptivePresentationControllerDelegate, UIApplication, UIDocumentPickerDelegate,
    UIDocumentPickerViewController, UIPresentationController, UIViewController,
};
use objc2_uniform_type_identifiers::{UTType, UTTypeData};
use rinch_core::file::{FileSource, LocalFile, ReadFuture};

use super::PickAnswer;
use super::export::{ExportFile, PickedCopy, Up};
use super::reply::{Reply, channel};

/// The copies picked (none for a save), or `None` for a cancel.
type Answer = io::Result<Option<Vec<PickedCopy>>>;

/// How often to look whether a dialog can go up, or has.
const LOOK: Duration = Duration::from_millis(50);
/// Looks before giving up with nothing to present from: an earlier dialog's
/// sheet is still leaving, or the app has no window yet.
const LOOKS_FOR_WINDOW: u32 = 40;
/// Looks before giving up on UIKit, which puts the picker up only once another
/// process has made its content.
const LOOKS_FOR_PICKER: u32 = 200;

/// Show the picker for files with these extensions (any file for none).
pub(super) fn pick(
    extensions: Vec<String>,
    multiple: bool,
) -> impl Future<Output = PickAnswer> + 'static {
    let answer = ask(move |session, mtm| {
        // SAFETY: a constant of the framework.
        let any = unsafe { UTTypeData };
        let mut types: Vec<Retained<UTType>> = extensions
            .iter()
            // An extension iOS does not know gets a type of its own.
            .filter_map(|e| UTType::typeWithFilenameExtension(&NSString::from_str(e)))
            .collect();
        if types.is_empty() {
            types.push(any.retain());
        }
        let picker = UIDocumentPickerViewController::initForOpeningContentTypes_asCopy(
            UIDocumentPickerViewController::alloc(mtm),
            &NSArray::from_retained_slice(&types),
            true,
        );
        picker.setAllowsMultipleSelection(multiple);
        show(picker, session, mtm);
    });
    async move {
        Ok(answer
            .await?
            .map(|copies| copies.into_iter().map(local_file).collect()))
    }
}

/// Offer `bytes` as a file called `name` for the user to put somewhere.
pub(super) fn save(
    name: String,
    bytes: Vec<u8>,
) -> impl Future<Output = io::Result<Option<()>>> + 'static {
    let answer = ask(move |session, _| {
        // Shared, so that no thread is a failure and not a dropped session.
        let session = Arc::new(Mutex::new(Some(session)));
        let take = |session: &Mutex<Option<Session>>| session.lock().ok()?.take();
        let writing = session.clone();
        // Written on a thread, as a `LocalFile` is read.
        let thread = std::thread::Builder::new().name("rinch-save".into());
        let started = thread.spawn(move || {
            let Some(mut session) = take(&writing) else {
                return;
            };
            let file = match ExportFile::write(&name, &bytes) {
                Ok(file) => file,
                Err(e) => return session.finish(Err(e)),
            };
            let path = file.path().to_string_lossy().into_owned();
            session.export = Some(file);
            on_main(move |mtm| {
                let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
                let picker = UIDocumentPickerViewController::initForExportingURLs_asCopy(
                    UIDocumentPickerViewController::alloc(mtm),
                    &NSArray::from_retained_slice(&[url]),
                    true,
                );
                show(picker, session, mtm);
            });
        });
        if let Err(e) = started
            && let Some(session) = take(&session)
        {
            session.finish(Err(e));
        }
    });
    async move { Ok(answer.await?.map(drop)) }
}

/// A copy as the app sees it, with no path: the copy goes with the last clone.
fn local_file(copy: PickedCopy) -> io::Result<LocalFile> {
    let on_disk = LocalFile::from_path(&copy.0)?;
    let (name, size) = (on_disk.name().to_string(), on_disk.size());
    let source = Rc::new(Copied {
        on_disk,
        copy: Rc::new(copy),
    });
    Ok(LocalFile::from_source(name, size, None, source))
}

struct Copied {
    on_disk: LocalFile,
    copy: Rc<PickedCopy>,
}

impl FileSource for Copied {
    fn read(&self) -> ReadFuture {
        let bytes = self.on_disk.bytes();
        // A read outlives the file it was asked of.
        let copy = self.copy.clone();
        Box::pin(async move {
            let bytes = bytes.await;
            drop(copy);
            bytes
        })
    }
}

/// Run `f` on the main queue, outside any event winit is handling.
fn on_main(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        f(MainThreadMarker::new().expect("the main queue runs on the main thread"))
    });
}

/// Start a dialog with `begin`, on the main queue, unless one is up.
fn ask(
    begin: impl FnOnce(Session, MainThreadMarker) + Send + 'static,
) -> impl Future<Output = Answer> + 'static {
    let (reply, answer) = channel();
    match Up::claim() {
        Some(up) => {
            let session = Session {
                reply,
                export: None,
                up,
            };
            on_main(move |mtm| begin(session, mtm));
        }
        None => reply.send(Err(io::Error::new(
            io::ErrorKind::ResourceBusy,
            "another file dialog is open",
        ))),
    }
    async move { answer.await.unwrap_or(Ok(None)) }
}

/// A dialog that has not answered. Dropped, it answers "cancelled".
struct Session {
    // First: the fields drop in order, and the answer may ask for the next
    // dialog. `finish` keeps the same order.
    up: Up,
    /// What is being saved, there until the answer.
    export: Option<ExportFile>,
    reply: Reply<Answer>,
}

impl Session {
    fn finish(self, answer: Answer) {
        let Self { up, export, reply } = self;
        drop((up, export));
        reply.send(answer);
    }
}

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass, and this one has no
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RinchDocumentPickerDelegate"]
    #[ivars = RefCell<Option<Session>>]
    struct Delegate;

    // SAFETY: nothing to uphold.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the methods have the protocol's signatures.
    unsafe impl UIDocumentPickerDelegate for Delegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn did_pick(&self, _picker: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            let saving = match &*self.ivars().borrow() {
                Some(session) => session.export.is_some(),
                None => return,
            };
            // A save's URLs are the user's new files, not copies to delete.
            let copies = if saving {
                Vec::new()
            } else {
                urls.iter()
                    .filter_map(|url| url.path())
                    .map(|path| PickedCopy(path.to_string().into()))
                    .collect()
            };
            self.finish(Ok(Some(copies)));
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn was_cancelled(&self, _picker: &UIDocumentPickerViewController) {
            self.finish(Ok(None));
        }
    }

    // SAFETY: as above.
    unsafe impl UIAdaptivePresentationControllerDelegate for Delegate {
        /// The sheet was swiped away. Not called when the picker closes itself.
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn did_dismiss(&self, _controller: &UIPresentationController) {
            self.finish(Ok(None));
        }
    }
);

impl Delegate {
    /// Answer, the first time.
    fn finish(&self, answer: Answer) {
        let session = self.ivars().borrow_mut().take();
        if let Some(session) = session {
            session.finish(answer);
        }
    }
}

/// Put `picker` up for `session`.
fn show(picker: Retained<UIDocumentPickerViewController>, session: Session, mtm: MainThreadMarker) {
    let delegate = Delegate::alloc(mtm).set_ivars(RefCell::new(Some(session)));
    // SAFETY: `NSObject`'s `init`.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    if let Some(sheet) = picker.presentationController() {
        // SAFETY: a weak property.
        unsafe { sheet.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    }
    // Both hold the delegate weakly: the picker is made to own it, so it lives
    // exactly as long.
    static KEY: u8 = 0;
    // SAFETY: two live objects, and a key with an address of its own.
    unsafe {
        objc2::ffi::objc_setAssociatedObject(
            Retained::as_ptr(&picker).cast::<AnyObject>().cast_mut(),
            (&raw const KEY).cast(),
            Retained::as_ptr(&delegate).cast::<AnyObject>().cast_mut(),
            objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
    }
    present(picker, delegate, LOOKS_FOR_WINDOW, false, mtm);
}

/// Present `picker` as soon as something can, and see that it goes up: UIKit
/// only logs that it would not.
fn present(
    picker: Retained<UIDocumentPickerViewController>,
    delegate: Retained<Delegate>,
    mut looks: u32,
    mut asked: bool,
    mtm: MainThreadMarker,
) {
    if picker.presentingViewController().is_some() {
        return;
    }
    if !asked && let Some(from) = presenter(mtm) {
        from.presentViewController_animated_completion(&picker, true, None);
        asked = true;
        looks = LOOKS_FOR_PICKER;
    }
    if looks == 0 {
        delegate.finish(Err(io::Error::other(if asked {
            "iOS did not show the file dialog"
        } else {
            "there is no window to show the file dialog from"
        })));
        return;
    }
    let parts = MainThreadBound::new((picker, delegate), mtm);
    let when = DispatchTime::try_from(LOOK).unwrap_or(DispatchTime::NOW);
    let _ = DispatchQueue::main().after(when, move || {
        let mtm = MainThreadMarker::new().expect("the main queue runs on the main thread");
        let (picker, delegate) = parts.into_inner(mtm);
        present(picker, delegate, looks - 1, asked, mtm);
    });
}

/// The view controller on top of the app's window; `None` with no window, or
/// while what is on top is leaving.
fn presenter(mtm: MainThreadMarker) -> Option<Retained<UIViewController>> {
    // winit's windows belong to the app, not to a scene.
    #[allow(deprecated)]
    let windows = UIApplication::sharedApplication(mtm).windows();
    let window = windows
        .iter()
        .find(|w| w.isKeyWindow())
        .or_else(|| windows.iter().next())?;
    let mut top = window.rootViewController()?;
    while let Some(over) = top.presentedViewController() {
        if over.isBeingDismissed() {
            return None;
        }
        top = over;
    }
    Some(top)
}

use super::defaults::FontDefaults;
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
use super::defaults::apply_generic_defaults;
#[cfg(doc)]
use super::new_font_context;
use super::repair::repair_generic_families;
use parley::fontique::{Collection, CollectionOptions, FamilyId, GenericFamily};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};

/// How many times this process has enumerated the installed fonts: 0 before
/// the first [`new_font_context`], 1 after it, and one more for each
/// [`refresh_system_fonts`].
///
/// Why one: fontique lists every installed font when a collection with system
/// fonts is created, and the cost follows the number of fonts (about 250 M
/// instructions for 1,328 fonts). rinch keeps several font contexts (each
/// document's, the app's hit-test one, a later window's), and when each made
/// its own collection an app's start-up scanned twice, 64% of a small app's
/// software start-up (#2467). A fontique `Collection` keeps its system fonts
/// behind an `Arc` and the rest by value, so a clone of one untouched
/// collection shares the scan and nothing else.
///
/// The cost of sharing: fonts installed after the scan are not seen until
/// [`refresh_system_fonts`] scans again (#2486).
pub fn system_font_scans() -> usize {
    SYSTEM_FONT_SCANS.load(Ordering::Relaxed)
}

static SYSTEM_FONT_SCANS: AtomicUsize = AtomicUsize::new(0);

/// Bumped by every [`refresh_system_fonts`]; see [`system_fonts_generation`].
static SYSTEM_FONTS_GENERATION: AtomicU64 = AtomicU64::new(0);

/// The shared scan [`new_font_context`] clones: `None` until the first
/// context or refresh. Never changed, and queried only through its
/// read-only system queries ([`system_font_paths`],
/// [`system_render_properties`]), which touch none of its own state, so each
/// clone starts exactly as `Collection::new` would have.
static TEMPLATE: Mutex<Option<Collection>> = Mutex::new(None);

/// Serialises [`refresh_system_fonts`], so two refreshes cannot interleave
/// their scans and leave the older one in place.
static REFRESH: Mutex<()> = Mutex::new(());

fn scan_system_fonts() -> Collection {
    SYSTEM_FONT_SCANS.fetch_add(1, Ordering::Relaxed);
    Collection::new(CollectionOptions::default())
}

/// The shared scan in `template` (the locked [`TEMPLATE`]), made first if
/// there is none, waking whoever waits for one.
fn scanned(template: &mut Option<Collection>) -> &mut Collection {
    if template.is_none() {
        *template = Some(scan_system_fonts());
        SCANNED.notify_all();
    }
    template.as_mut().expect("scanned just now")
}

/// A fresh collection over the system fonts, scanned the first time and
/// shared from then on.
pub(super) fn system_collection() -> Collection {
    let mut template = TEMPLATE.lock().unwrap_or_else(PoisonError::into_inner);
    scanned(&mut template).clone()
}

/// Enumerate the installed fonts again, and make that the scan every font
/// context built from here on starts from (#2486).
///
/// Blocking: the scan costs what the start-up one did (about 250 M
/// instructions for 1,328 fonts), so call it off the UI thread; it takes no
/// lock a context build waits on while it scans. Contexts that already exist
/// keep the old fonts until their owner rebuilds them: a `RinchApp` does that
/// on its next frame, when it sees [`system_fonts_generation`] move. That is
/// what `rinch::fonts::refresh` and the fontconfig watch call.
pub fn refresh_system_fonts() {
    let _serial = REFRESH.lock().unwrap_or_else(PoisonError::into_inner);
    let fresh = scan_system_fonts();
    *TEMPLATE.lock().unwrap_or_else(PoisonError::into_inner) = Some(fresh);
    SCANNED.notify_all();
    SYSTEM_FONTS_GENERATION.fetch_add(1, Ordering::Release);
}

/// Woken whenever [`TEMPLATE`] gets a scan; see [`system_font_paths_once_scanned`].
static SCANNED: Condvar = Condvar::new();

/// What the current shared scan read: its configuration files, its included
/// configuration directories, and its font directories, from the
/// configuration the scan itself was made with (#2537; fontique's
/// `Collection::system_font_paths`, fontconfig only, empty elsewhere). Scans
/// first if nothing has, as [`new_font_context`] would.
///
/// This is what to watch to know the scan is out of date. It reads no
/// configuration of its own: before #2537 the font watch loaded a second
/// fontconfig configuration for this (about 45 M instructions).
pub fn system_font_paths() -> parley::fontique::SystemFontPaths {
    let mut template = TEMPLATE.lock().unwrap_or_else(PoisonError::into_inner);
    scanned(&mut template).system_font_paths()
}

/// What the shared scan read, as [`system_font_paths`] says, once something
/// else has scanned: waits up to `timeout` for the first scan and returns
/// `None` if there is still none. It never scans itself (#2774).
///
/// For a watcher started before the process's first font context: the
/// start-up scan stays on the thread that needs the fonts (the first
/// document's), and the watcher neither does it nor holds up whoever waits
/// for it.
pub fn system_font_paths_once_scanned(
    timeout: std::time::Duration,
) -> Option<parley::fontique::SystemFontPaths> {
    let template = TEMPLATE.lock().unwrap_or_else(PoisonError::into_inner);
    let (template, _) = SCANNED
        .wait_timeout_while(template, timeout, |t| t.is_none())
        .unwrap_or_else(PoisonError::into_inner);
    template.as_ref().map(Collection::system_font_paths)
}

/// What [`warm_generic_families`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FontWarmUp {
    /// The families it looked up.
    pub families: usize,
    /// The time spent in the look-ups themselves (the pauses between them
    /// left out).
    pub lookups: std::time::Duration,
    /// The longest single look-up: about the longest a document that needs
    /// a family meanwhile waits for the lock.
    pub longest: std::time::Duration,
}

/// Resolve, in the shared scan, every family a document's generic families
/// list (`sans-serif` first, then `system-ui`, `serif` and `monospace`, each
/// headed by `defaults`' families as [`new_font_context`] heads them on a
/// desktop) and every family `defaults.standard` names: a warm-up for a
/// thread of its own (#2552). Never scans: with no scan yet it does nothing
/// and answers [`FontWarmUp::default`].
///
/// Why: a glyph the first families of a font stack do not have (a menu's
/// `✓`, an arrow) makes shaping walk the generic list, family by family,
/// until one has it, and the first lookup of each family is an `FcFontSort`
/// over every installed font (about 1–4 ms each). The first menu of a
/// process paid that for over a hundred families, 80–560 ms before its
/// first frame. The answers are kept in the scan every font context shares
/// (fontique keeps them behind one lock), so a family resolved here is free
/// for every document from then on. Each lookup holds that lock for itself
/// alone, with a pause after it, so a document that needs a family
/// meanwhile waits for about one lookup ([`FontWarmUp::longest`]).
pub fn warm_generic_families(defaults: &FontDefaults) -> FontWarmUp {
    use std::time::{Duration, Instant};
    if TEMPLATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_none()
    {
        return FontWarmUp::default();
    }
    // The lists as a document's context has them, over the shared scan.
    let mut collection = system_collection();
    repair_generic_families(&mut collection);
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    apply_generic_defaults(&mut collection, defaults);
    let mut ids: Vec<FamilyId> = defaults
        .standard
        .split(',')
        .filter_map(|name| collection.family_id(name.trim().trim_matches(['"', '\''])))
        .collect();
    for generic in [
        GenericFamily::SansSerif,
        GenericFamily::SystemUi,
        GenericFamily::Serif,
        GenericFamily::Monospace,
    ] {
        ids.extend(collection.generic_families(generic));
    }
    let mut seen = std::collections::HashSet::new();
    let mut done = FontWarmUp::default();
    for id in ids {
        if !seen.insert(id) {
            continue;
        }
        let started = Instant::now();
        let _ = collection.family(id);
        let took = started.elapsed();
        done.families += 1;
        done.lookups += took;
        done.longest = done.longest.max(took);
        // A pause between lookups: the lock is no fair one, and a loop that
        // takes it again at once kept a document waiting on it for 260 ms.
        std::thread::sleep(Duration::from_millis(1));
    }
    done
}

/// The system's rendering properties for the family `name` (antialiasing,
/// hinting, subpixel order, LCD filter), from the configuration the shared
/// scan was made with (#2773; fontique's `Collection::system_render_properties`,
/// fontconfig only, `None` elsewhere). Scans first if nothing has, as
/// [`new_font_context`] would.
///
/// One `FcFontMatch` on the scan's configuration: it reads no configuration
/// of its own. Before #2773 `rinch::text_rasterization` loaded a second
/// configuration and its fonts for this (`FcInitLoadConfigAndFonts`, about
/// 45 M instructions at every start).
pub fn system_render_properties(name: &str) -> Option<parley::fontique::SystemRenderProperties> {
    let mut template = TEMPLATE.lock().unwrap_or_else(PoisonError::into_inner);
    scanned(&mut template).system_render_properties(name)
}

/// How many times [`refresh_system_fonts`] has replaced the shared scan. A
/// font context built while this read `n` holds the fonts of scan `n` or a
/// later one, so its owner records the value **before** building it and
/// rebuilds when the value moves.
pub fn system_fonts_generation() -> u64 {
    SYSTEM_FONTS_GENERATION.load(Ordering::Acquire)
}

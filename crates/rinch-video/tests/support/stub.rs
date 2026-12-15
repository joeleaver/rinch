//! Shared libraries that look like libmpv, compiled on the spot. Used by the
//! integration tests and, included by path, by the crate's own.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Every function the crate resolves, read from its declarations.
pub fn symbols() -> Vec<&'static str> {
    include_str!("../../src/native/libmpv/ffi.rs")
        .lines()
        .filter_map(|line| line.trim().split_once(':'))
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("mpv_"))
        .collect()
}

/// Compile a library answering client API `major.minor` and exporting
/// `symbols`, none of which can be called.
pub fn build(dir: &Path, name: &str, version: (u32, u32), symbols: &[&str]) -> PathBuf {
    build_with(dir, name, version, symbols, &[])
}

/// [`build`], with more arguments for `rustc`.
pub fn build_with(
    dir: &Path,
    name: &str,
    (major, minor): (u32, u32),
    symbols: &[&str],
    args: &[&str],
) -> PathBuf {
    let mut source = format!(
        "#[no_mangle] pub extern \"C\" fn mpv_client_api_version() -> std::os::raw::c_ulong \
         {{ {major} << 16 | {minor} }}\n"
    );
    for symbol in symbols {
        source +=
            &format!("#[no_mangle] pub extern \"C\" fn {symbol}() {{ std::process::abort() }}\n");
    }
    compile_with(dir, name, &source, args)
}

/// Compile `source` as a shared library.
pub fn compile(dir: &Path, name: &str, source: &str) -> PathBuf {
    compile_with(dir, name, source, &[])
}

/// [`compile`], with more arguments for `rustc`.
pub fn compile_with(dir: &Path, name: &str, source: &str, args: &[&str]) -> PathBuf {
    let file = dir.join(format!("{name}.rs"));
    std::fs::write(&file, source).unwrap();
    let library = dir.join(format!(
        "{}{name}{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    ));
    // In the crate's folder, where the pinned toolchain is the one used.
    let output = Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into()))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["--edition=2021", "--crate-type=cdylib", "-o"])
        .arg(&library)
        .arg(&file)
        .args(args)
        .output()
        .expect("rustc runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    library
}

/// [`build`], of a library that can be asked for its `mpv-version`, which is
/// `text`. With an empty one it cannot make a core.
#[allow(dead_code)]
pub fn build_release(dir: &Path, name: &str, version: (u32, u32), text: &str) -> PathBuf {
    build_release_failing(dir, name, version, text, Fails::Nothing)
}

/// Which step of asking a library its release fails, and with which of mpv's
/// error codes.
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub enum Fails {
    Nothing,
    Initialize(i32),
    GetProperty(i32),
}

/// [`build_release`], where `fails` fails. mpv's text for any error code is
/// "error <code>".
#[allow(dead_code)]
pub fn build_release_failing(
    dir: &Path,
    name: &str,
    (major, minor): (u32, u32),
    text: &str,
    fails: Fails,
) -> PathBuf {
    let (initialize, get) = match fails {
        Fails::Nothing => (0, 0),
        Fails::Initialize(code) => (code, 0),
        Fails::GetProperty(code) => (0, code),
    };
    let mut source = format!(
        r#"
use std::ffi::{{c_char, c_int, c_ulong, c_void, CStr}};
const TEXT: &str = {text:?};
static mut CORE: u8 = 0;
#[no_mangle] pub extern "C" fn mpv_client_api_version() -> c_ulong {{ {major} << 16 | {minor} }}
#[no_mangle] pub extern "C" fn mpv_create() -> *mut c_void {{
    if TEXT.is_empty() {{ std::ptr::null_mut() }} else {{ std::ptr::addr_of_mut!(CORE).cast() }}
}}
#[no_mangle] pub extern "C" fn mpv_set_option_string(
    _: *mut c_void, _: *const c_char, _: *const c_char) -> c_int {{ 0 }}
#[no_mangle] pub extern "C" fn mpv_initialize(_: *mut c_void) -> c_int {{ {initialize} }}
#[no_mangle] pub extern "C" fn mpv_destroy(_: *mut c_void) {{}}
#[no_mangle] pub extern "C" fn mpv_free(_: *mut c_void) {{}}
#[no_mangle] pub extern "C" fn mpv_error_string(code: c_int) -> *const c_char {{
    Box::leak(format!("error {{code}}\0").into_boxed_str()).as_ptr().cast()
}}
#[no_mangle] pub unsafe extern "C" fn mpv_get_property(
    _: *mut c_void, name: *const c_char, format: c_int, data: *mut *const u8) -> c_int {{
    if format != 1 || CStr::from_ptr(name).to_bytes() != b"mpv-version" {{ return -8; }}
    if {get} < 0 {{ return {get}; }}
    *data = concat!({text:?}, "\0").as_ptr();
    0
}}
"#
    );
    const ANSWERED: &[&str] = &[
        "mpv_create",
        "mpv_set_option_string",
        "mpv_initialize",
        "mpv_destroy",
        "mpv_free",
        "mpv_error_string",
        "mpv_get_property",
    ];
    for symbol in symbols().iter().filter(|s| !ANSWERED.contains(s)) {
        source +=
            &format!("#[no_mangle] pub extern \"C\" fn {symbol}() {{ std::process::abort() }}\n");
    }
    compile(dir, name, &source)
}

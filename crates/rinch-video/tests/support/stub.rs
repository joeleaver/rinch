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
pub fn build(dir: &Path, name: &str, (major, minor): (u32, u32), symbols: &[&str]) -> PathBuf {
    let mut source = format!(
        "#[no_mangle] pub extern \"C\" fn mpv_client_api_version() -> std::os::raw::c_ulong \
         {{ {major} << 16 | {minor} }}\n"
    );
    for symbol in symbols {
        source +=
            &format!("#[no_mangle] pub extern \"C\" fn {symbol}() {{ std::process::abort() }}\n");
    }
    compile(dir, name, &source)
}

/// Compile `source` as a shared library.
pub fn compile(dir: &Path, name: &str, source: &str) -> PathBuf {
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
        .output()
        .expect("rustc runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    library
}

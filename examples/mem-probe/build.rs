//! With `shared-rinch`, the executable finds `librinch_dylib.so` and the
//! toolchain's `libstd-*.so` beside itself, through an `$ORIGIN` run path
//! set at link time (docs/design/shared-library.md, "Packaging"). Setting
//! it afterwards with `patchelf` moves the dynamic symbol tables into a new
//! writable segment, which every process then maps.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_SHARED_RINCH").is_some() {
        println!("cargo::rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }
}

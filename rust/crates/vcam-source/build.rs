//! COM looks for fixed export names. They are given here, to this DLL alone:
//! crates that link the library (the DirectShow filter has the same two names)
//! must not inherit them when cargo builds both with one feature set.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let is = |key: &str, value: &str| std::env::var(key).is_ok_and(|v| v == value);
    // The Frame Server is 64-bit; 32-bit names would be decorated differently.
    if is("CARGO_CFG_TARGET_ENV", "msvc")
        && is("CARGO_CFG_TARGET_POINTER_WIDTH", "64")
        && std::env::var_os("CARGO_FEATURE_MF_SERVER").is_some()
    {
        for name in ["GetClassObject", "CanUnloadNow"] {
            println!("cargo:rustc-cdylib-link-arg=/EXPORT:Dll{name}=VcamSource{name},PRIVATE");
        }
    }
}

//! The filter loads inside other programs, 32-bit ones too, so it must not need
//! the Visual C++ redistributable: its runtime is linked in. The UCRT it also
//! uses is part of Windows 10.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Static start-up code and vcruntime; `ucrt.lib` stays the system one.
        for arg in [
            "/NODEFAULTLIB:msvcrt.lib",
            "/NODEFAULTLIB:vcruntime.lib",
            "/NODEFAULTLIB:libucrt.lib",
            "/DEFAULTLIB:libcmt.lib",
            "/DEFAULTLIB:libvcruntime.lib",
            "/DEFAULTLIB:ucrt.lib",
        ] {
            println!("cargo:rustc-link-arg-cdylib={arg}");
        }
    }
}

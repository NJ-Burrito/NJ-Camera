//! The icon and version details of the program, and the camera files carried inside it. For a
//! release build they are built first, each in a call of its own:
//! `cargo build --release -p vcam-source`, `cargo build --release -p vcam-dshow`, the same with
//! `--target i686-pc-windows-msvc`, then `-p camera-workbench`.

use std::path::PathBuf;

fn main() {
    // ONNX Runtime's prebuilt library names DirectML.dll although only the processor is used:
    // load it when first called, which is never.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:DirectML.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    // OUT_DIR is <target>/<profile>/build/<package>/out; a build for another processor is
    // under <target>/<triple>/<profile>.
    let profile = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(|p| p.parent());
    let thirty_two = profile.and_then(|p| {
        Some(
            p.parent()?
                .join("i686-pc-windows-msvc")
                .join(p.file_name()?),
        )
    });
    for (from, file, carried) in [
        (
            profile.map(PathBuf::from),
            "vcam_source.dll",
            "vcam_source.dll",
        ),
        (
            profile.map(PathBuf::from),
            "vcam_dshow.dll",
            "vcam_dshow64.dll",
        ),
        (thirty_two, "vcam_dshow.dll", "vcam_dshow32.dll"),
    ] {
        let bytes = from
            .map(|p| p.join(file))
            .and_then(|p| {
                println!("cargo:rerun-if-changed={}", p.display());
                std::fs::read(p).ok()
            })
            .unwrap_or_default();
        std::fs::write(out.join(carried), bytes).expect("OUT_DIR is writable");
    }

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/open-camera.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/open-camera.ico")
            .set("ProductName", "Open Camera")
            .set("FileDescription", "Open Camera")
            .set("OriginalFilename", "Open Camera.exe")
            .set("LegalCopyright", "Nader Alzghoul. MIT licence.")
            .compile()
            .expect("the Windows resource compiler runs");
    }
}

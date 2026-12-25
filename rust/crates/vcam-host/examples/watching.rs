//! Prints which programs read our cameras, as the window's "Seen by" is told.

#[cfg(windows)]
fn main() {
    println!("seen by: {:?}", vcam_host::cameras_in_use());
    println!("loaded:  {:?}", vcam_host::filter_loaded_by());
}

#[cfg(not(windows))]
fn main() {}

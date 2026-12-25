//! GPU rendering of Open Camera's effects: frame, faces and a stack in; a picture out.
//!
//! ```no_run
//! # use open_camera_render::*;
//! # use open_camera_effect_core::{framing::Framing, pack2::{Stack, StackItem}, picture::PictureSettings};
//! # let rgb = vec![0; 640 * 480 * 3];
//! let library = Library::builtin();
//! let mut renderer = Renderer::headless()?;
//! let stack = Stack { items: vec![StackItem::new("round-glasses")] };
//! renderer.render(
//!     &library,
//!     &Frame { rgb: &rgb, width: 640, height: 480 },
//!     &Scene {
//!         faces: &[],
//!         mask: None,
//!         stack: &stack,
//!         framing: &Framing::default(),
//!         picture: &PictureSettings::default(),
//!         time: 0.0,
//!     },
//! )?;
//! let (rgba, width, height) = renderer.read_rgba()?;
//! # Ok::<(), RenderError>(())
//! ```

mod art;
mod builtin_art;
mod engine;
mod gpu;
mod library;
mod pipes;
mod scene;
mod text;
mod trigger;

pub use trigger::Follow;

pub use engine::{Frame, RenderError, Renderer, Scene, SharedFrame, Thumbnails};
pub use library::{Library, LibraryError};
pub use text::BOLD as FONT_BOLD;
#[cfg(windows)]
pub use text::face as text_face;

/// Decodes a picture to be sure it can be drawn, and gives its width and height
/// (an SVG's as drawn at 256 pixels). `name` ends in `.png` or `.svg`.
pub fn picture_size(name: &str, data: &[u8]) -> Result<(u32, u32), String> {
    let art = art::rasterize(name, data, 256)?;
    if art.levels[0].as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return Err("nothing in it can be seen; choose another picture".into());
    }
    Ok((art.width, art.height))
}
pub use open_camera_face::{Face, Mask};
/// The graphics library the textures belong to.
pub use wgpu;

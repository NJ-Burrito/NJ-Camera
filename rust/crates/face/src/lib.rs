//! Face tracking and person segmentation: an RGB frame in; landmarks, pose and a mask out.
//!
//! The models are MediaPipe's (Apache-2.0) converted to ONNX and run by ONNX Runtime
//! on the processor.

mod detect;
mod geometry;
pub mod mesh;
mod sample;
mod segment;
mod tracker;

pub use geometry::{HeadFrame, Pose, Smoother, blink, brows, head_frame, mouth_open, smile};
pub use segment::{Mask, Segmenter};
pub use tracker::{Face, Tracker};

use std::sync::OnceLock;

use ort::{
    environment::Environment,
    session::{Session, builder::GraphOptimizationLevel},
};

#[derive(Debug)]
pub enum Error {
    /// ONNX Runtime refused to load or run a model.
    Runtime(String),
    /// The frame's size and buffer do not match.
    Frame,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Runtime(message) => write!(f, "model runtime: {message}"),
            Self::Frame => write!(f, "frame size does not match its buffer"),
        }
    }
}

impl std::error::Error for Error {}

impl<T> From<ort::Error<T>> for Error {
    fn from(error: ort::Error<T>) -> Self {
        Self::Runtime(error.to_string())
    }
}

fn check(rgb: &[u8], width: u32, height: u32) -> Result<(), Error> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(3));
    if width == 0 || height == 0 || expected != Some(rgb.len()) {
        return Err(Error::Frame);
    }
    Ok(())
}

/// One ONNX Runtime for the process, with its telemetry off.
fn environment() -> Result<Environment, Error> {
    static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();
    if let Some(environment) = ENVIRONMENT.get() {
        return Ok(environment.clone());
    }
    let built = ort::init().with_telemetry(false).build()?;
    Ok(ENVIRONMENT.get_or_init(|| built).clone())
}

/// The models are small, so they run on the processor: one thread that sleeps between runs
/// (no spinning). On the graphics card each one cost 160 to 200 MB of memory for DirectML
/// against under 20 MB here, with the same landmarks.
fn load(model: &[u8]) -> Result<Session, Error> {
    Ok(Session::builder(&environment()?)?
        .with_optimization_level(GraphOptimizationLevel::Level3)?
        .with_intra_threads(1)?
        .with_intra_op_spinning(false)?
        .commit_from_memory(model)?)
}

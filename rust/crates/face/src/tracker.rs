//! Follows up to two faces from frame to frame.

use ort::{inputs, session::Session, value::TensorRef};

use crate::{
    Error, Pose, Smoother, blink, brows, check,
    detect::{Detector, overlaps},
    head_frame, load, mouth_open,
    sample::Region,
    smile,
};

const INPUT: usize = 256;
const POINTS: usize = 478;
pub const MAX_FACES: usize = 2;
/// While one face is followed, a second one is looked for this often (frames).
const SEARCH_EVERY: u32 = 10;

#[derive(Clone, Debug)]
pub struct Face {
    /// Stays the same while this face is followed.
    pub id: u32,
    /// 478 points in frame pixels (468 mesh points, then 10 around the irises).
    /// z is in the same units; smaller is nearer the camera.
    pub landmarks: Vec<[f32; 3]>,
    pub pose: Pose,
    /// 0 closed, 1 wide open.
    pub mouth_open: f32,
    /// 0 open, 1 shut: picture-left eye, picture-right eye.
    pub blink: [f32; 2],
    /// [`smile`](crate::smile): the mouth's width and the corners' height.
    pub smile: [f32; 2],
    /// [`brows`](crate::brows): larger with raised eyebrows.
    pub brows: f32,
}

impl Face {
    /// A face from landmarks alone, for tests and stills.
    pub fn from_landmarks(id: u32, landmarks: Vec<[f32; 3]>) -> Self {
        Self {
            id,
            pose: head_frame(&landmarks, false).pose(),
            mouth_open: mouth_open(&landmarks),
            blink: blink(&landmarks),
            smile: smile(&landmarks),
            brows: brows(&landmarks),
            landmarks,
        }
    }
}

struct Track {
    id: u32,
    region: Region,
    smoother: Option<Smoother>,
}

pub struct Tracker {
    detector: Detector,
    landmarks: Session,
    tracks: Vec<Track>,
    faces: Vec<Face>,
    buffer: Vec<f32>,
    next_id: u32,
    frame: u32,
    last_time: Option<f64>,
    size: (u32, u32),
    turns: u8,
}

impl Tracker {
    pub fn new() -> Result<Self, Error> {
        let landmarks = load(include_bytes!("../models/face_landmarks_detector.onnx"))?;
        Ok(Self {
            detector: Detector::new()?,
            landmarks,
            tracks: Vec::new(),
            faces: Vec::new(),
            buffer: Vec::new(),
            next_id: 0,
            frame: 0,
            last_time: None,
            size: (0, 0),
            turns: 0,
        })
    }

    /// Clockwise quarter turns that make the camera picture upright (a camera mounted sideways).
    pub fn set_quarter_turns(&mut self, turns: u8) {
        if self.turns != turns % 4 {
            self.turns = turns % 4;
            self.tracks.clear();
        }
    }

    /// Forgets all faces, for a change of source or an unrelated still.
    pub fn reset(&mut self) {
        self.tracks.clear();
        self.faces.clear();
        self.frame = 0;
        self.last_time = None;
    }

    /// `seconds` is the frame's time on any steadily rising clock.
    pub fn track(
        &mut self,
        rgb: &[u8],
        width: u32,
        height: u32,
        seconds: f64,
    ) -> Result<&[Face], Error> {
        check(rgb, width, height)?;
        // Faces followed in another picture size mean nothing here.
        if self.size != (width, height) {
            self.size = (width, height);
            self.tracks.clear();
        }
        let (w, h) = (width as usize, height as usize);
        let dt = self
            .last_time
            .map_or(1.0 / 30.0, |last| (seconds - last) as f32);
        self.last_time = Some(seconds);

        let search = self.tracks.is_empty()
            || (self.tracks.len() < MAX_FACES && self.frame.is_multiple_of(SEARCH_EVERY));
        self.frame = self.frame.wrapping_add(1);
        if search {
            for found in self.detector.detect(rgb, w, h, self.turns)? {
                if self.tracks.len() < MAX_FACES
                    && !self
                        .tracks
                        .iter()
                        .any(|t| overlaps(&t.region, &found.region))
                {
                    self.tracks.push(Track {
                        id: self.next_id,
                        region: found.region,
                        smoother: None,
                    });
                    self.next_id = self.next_id.wrapping_add(1);
                }
            }
        }

        self.faces.clear();
        let mut kept: Vec<Track> = Vec::new();
        for mut track in std::mem::take(&mut self.tracks) {
            let Some(mut points) = self.run_landmarks(rgb, w, h, &track.region)? else {
                continue;
            };
            let region = next_region(&points);
            if kept.iter().any(|k| overlaps(&k.region, &region)) {
                continue;
            }
            track.region = region;
            let size = head_frame(&points, false).width;
            match &mut track.smoother {
                Some(smoother) => smoother.apply(&mut points, size, dt),
                None => track.smoother = Some(Smoother::new(&points)),
            }
            self.faces.push(Face::from_landmarks(track.id, points));
            kept.push(track);
        }
        self.tracks = kept;
        Ok(&self.faces)
    }

    fn run_landmarks(
        &mut self,
        rgb: &[u8],
        width: usize,
        height: usize,
        region: &Region,
    ) -> Result<Option<Vec<[f32; 3]>>, Error> {
        region.sample(
            rgb,
            (width, height),
            (INPUT, INPUT),
            (1.0 / 255.0, 0.0),
            &mut self.buffer,
        );
        let tensor = TensorRef::from_array_view(([1, INPUT, INPUT, 3], self.buffer.as_slice()))?;
        let outputs = self.landmarks.run(inputs![tensor])?;
        let (_, presence) = outputs["Identity_1"].try_extract_tensor::<f32>()?;
        if 1.0 / (1.0 + (-presence[0]).exp()) < 0.5 {
            return Ok(None);
        }
        let (_, raw) = outputs["Identity"].try_extract_tensor::<f32>()?;
        let depth = region.size[0] / INPUT as f32;
        Ok(Some(
            raw.as_chunks::<3>()
                .0
                .iter()
                .take(POINTS)
                .map(|&[x, y, z]| {
                    let [x, y] = region.frame_point(x / INPUT as f32, y / INPUT as f32);
                    [x, y, z * depth]
                })
                .collect(),
        ))
    }
}

/// The square for the next frame, from this frame's landmarks.
fn next_region(points: &[[f32; 3]]) -> Region {
    // Outer eye corners give the tilt.
    let (a, b) = (points[33], points[263]);
    let angle = (b[1] - a[1]).atan2(b[0] - a[0]);
    let (sin, cos) = angle.sin_cos();
    // Bounding box in the tilted axes.
    let mut lo = [f32::MAX; 2];
    let mut hi = [f32::MIN; 2];
    for p in points {
        let q = [p[0] * cos + p[1] * sin, -p[0] * sin + p[1] * cos];
        for c in 0..2 {
            lo[c] = lo[c].min(q[c]);
            hi[c] = hi[c].max(q[c]);
        }
    }
    let (x, y) = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
    let side = (hi[0] - lo[0]).max(hi[1] - lo[1]) * 1.5;
    Region {
        centre: [x * cos - y * sin, x * sin + y * cos],
        size: [side, side],
        angle,
    }
}

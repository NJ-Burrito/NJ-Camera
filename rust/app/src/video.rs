use std::{
    fs::File,
    io::{Seek, SeekFrom, Write},
    path::PathBuf,
    sync::mpsc,
    thread::{self, JoinHandle},
};

use open_camera_effect_core::RgbFrame;

pub struct VideoRecorder {
    sender: Option<mpsc::SyncSender<RgbFrame>>,
    worker: Option<JoinHandle<Result<(), String>>>,
    pub path: PathBuf,
}

impl VideoRecorder {
    pub fn start(path: PathBuf) -> Self {
        let (sender, receiver): (mpsc::SyncSender<RgbFrame>, mpsc::Receiver<RgbFrame>) =
            mpsc::sync_channel(2);
        let worker_path = path.clone();
        let worker = thread::spawn(move || {
            let first = receiver
                .recv()
                .map_err(|_| "No camera frames arrived.".to_owned())?;
            let mut avi = AviWriter::new(worker_path, first.width, first.height, 10)?;
            avi.push(&first)?;
            while let Ok(frame) = receiver.recv() {
                avi.push(&frame)?;
            }
            avi.finish()
        });
        Self {
            sender: Some(sender),
            worker: Some(worker),
            path,
        }
    }

    pub fn push(&self, frame: &RgbFrame) {
        if let Some(sender) = &self.sender {
            let _ = sender.try_send(frame.clone());
        }
    }

    pub fn stop(mut self) -> Result<PathBuf, String> {
        self.sender.take();
        self.worker
            .take()
            .expect("recorder worker exists")
            .join()
            .map_err(|_| "Video encoder stopped unexpectedly.".to_owned())??;
        Ok(self.path)
    }
}

struct AviWriter {
    file: File,
    width: u32,
    height: u32,
    fps: u32,
    movi_size_pos: u64,
    movi_start: u64,
    frames: Vec<(u32, u32)>,
    frame_bytes: u64,
}

impl AviWriter {
    fn new(path: PathBuf, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        let mut file = File::create(path).map_err(|e| e.to_string())?;
        file.write_all(b"RIFF\0\0\0\0AVI ")
            .map_err(|e| e.to_string())?;
        let hdrl = list(&mut file, b"hdrl")?;
        chunk(&mut file, b"avih", &avih(width, height, fps, 0))?;
        let strl = list(&mut file, b"strl")?;
        let mut strh = Vec::new();
        strh.extend_from_slice(b"vidsMJPG");
        strh.extend_from_slice(&[0; 12]);
        put32(&mut strh, fps);
        put32(&mut strh, 0);
        put32(&mut strh, 0);
        put32(&mut strh, 0);
        put32(&mut strh, 1);
        put32(&mut strh, 0);
        put32(&mut strh, 0xffff_ffff);
        put32(&mut strh, width * height * 3);
        put32(&mut strh, 0);
        put32(&mut strh, width);
        put32(&mut strh, height);
        chunk(&mut file, b"strh", &strh)?;
        let mut strf = Vec::new();
        put32(&mut strf, 40);
        put32(&mut strf, width);
        put32(&mut strf, height);
        put16(&mut strf, 1);
        put16(&mut strf, 24);
        strf.extend_from_slice(b"MJPG");
        put32(&mut strf, width * height * 3);
        put32(&mut strf, 0);
        put32(&mut strf, 0);
        put32(&mut strf, 0);
        put32(&mut strf, 0);
        chunk(&mut file, b"strf", &strf)?;
        end_list(&mut file, strl)?;
        end_list(&mut file, hdrl)?;
        file.write_all(b"LIST\0\0\0\0movi")
            .map_err(|e| e.to_string())?;
        let movi_size_pos = file.stream_position().map_err(|e| e.to_string())? - 8;
        let movi_start = file.stream_position().map_err(|e| e.to_string())?;
        Ok(Self {
            file,
            width,
            height,
            fps,
            movi_size_pos,
            movi_start,
            frames: Vec::new(),
            frame_bytes: 0,
        })
    }
    fn push(&mut self, frame: &RgbFrame) -> Result<(), String> {
        if frame.width != self.width || frame.height != self.height {
            return Err("Camera frame size changed during recording.".into());
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85)
            .encode(
                &frame.pixels,
                self.width,
                self.height,
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| e.to_string())?;
        let pos = self.file.stream_position().map_err(|e| e.to_string())?;
        let offset = (pos - self.movi_start) as u32;
        let size = jpeg.len() as u32;
        self.file
            .write_all(b"00dc")
            .and_then(|_| self.file.write_all(&size.to_le_bytes()))
            .and_then(|_| self.file.write_all(&jpeg))
            .map_err(|e| e.to_string())?;
        if size % 2 == 1 {
            self.file.write_all(&[0]).map_err(|e| e.to_string())?;
        }
        self.frames.push((offset, size));
        self.frame_bytes += size as u64;
        Ok(())
    }
    fn finish(mut self) -> Result<(), String> {
        let movi_end = self.file.stream_position().map_err(|e| e.to_string())?;
        let movi_size = (movi_end - self.movi_size_pos - 4) as u32;
        self.file
            .seek(SeekFrom::Start(self.movi_size_pos))
            .and_then(|_| self.file.write_all(&movi_size.to_le_bytes()))
            .map_err(|e| e.to_string())?;
        self.file
            .seek(SeekFrom::Start(movi_end))
            .map_err(|e| e.to_string())?;
        let mut idx = Vec::new();
        for (offset, size) in &self.frames {
            idx.extend_from_slice(b"00dc");
            put32(&mut idx, 0x10);
            put32(&mut idx, *offset);
            put32(&mut idx, *size)
        }
        chunk(&mut self.file, b"idx1", &idx)?;
        let end = self.file.stream_position().map_err(|e| e.to_string())?;
        self.file
            .seek(SeekFrom::Start(4))
            .and_then(|_| self.file.write_all(&((end - 8) as u32).to_le_bytes()))
            .map_err(|e| e.to_string())?;
        self.file
            .seek(SeekFrom::Start(32))
            .and_then(|_| self.file.write_all(&(1_000_000 / self.fps).to_le_bytes()))
            .and_then(|_| {
                self.file.write_all(
                    &(self.frame_bytes * self.fps as u64)
                        .min(u32::MAX as u64)
                        .to_le_bytes(),
                )
            })
            .and_then(|_| self.file.seek(SeekFrom::Start(48)))
            .and_then(|_| {
                self.file
                    .write_all(&(self.frames.len() as u32).to_le_bytes())
            })
            .and_then(|_| self.file.seek(SeekFrom::Start(140)))
            .and_then(|_| {
                self.file
                    .write_all(&(self.frames.len() as u32).to_le_bytes())
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
fn put16(v: &mut Vec<u8>, n: u16) {
    v.extend_from_slice(&n.to_le_bytes())
}
fn put32(v: &mut Vec<u8>, n: u32) {
    v.extend_from_slice(&n.to_le_bytes())
}
fn chunk(w: &mut File, id: &[u8; 4], data: &[u8]) -> Result<(), String> {
    w.write_all(id)
        .and_then(|_| w.write_all(&(data.len() as u32).to_le_bytes()))
        .and_then(|_| w.write_all(data))
        .and_then(|_| {
            if data.len() % 2 == 1 {
                w.write_all(&[0])
            } else {
                Ok(())
            }
        })
        .map_err(|e| e.to_string())
}
fn list(w: &mut File, id: &[u8; 4]) -> Result<u64, String> {
    let start = w.stream_position().map_err(|e| e.to_string())?;
    w.write_all(b"LIST\0\0\0\0")
        .and_then(|_| w.write_all(id))
        .map_err(|e| e.to_string())?;
    Ok(start)
}
fn end_list(w: &mut File, start: u64) -> Result<(), String> {
    let end = w.stream_position().map_err(|e| e.to_string())?;
    w.seek(SeekFrom::Start(start + 4))
        .and_then(|_| w.write_all(&((end - start - 8) as u32).to_le_bytes()))
        .and_then(|_| w.seek(SeekFrom::Start(end)))
        .map(|_| ())
        .map_err(|e| e.to_string())
}
fn avih(w: u32, h: u32, fps: u32, frames: u32) -> Vec<u8> {
    let mut a = Vec::new();
    put32(&mut a, 1_000_000 / fps);
    put32(&mut a, 0);
    put32(&mut a, 0);
    put32(&mut a, 0x10);
    put32(&mut a, frames);
    put32(&mut a, 0);
    put32(&mut a, 1);
    put32(&mut a, w * h * 3);
    put32(&mut a, w);
    put32(&mut a, h);
    a.extend_from_slice(&[0; 16]);
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn writes_two_frame_mjpeg_avi() {
        let path = std::env::temp_dir().join("open-camera-video-smoke.avi");
        let mut w = AviWriter::new(path.clone(), 16, 16, 10).unwrap();
        for color in [[220, 40, 40], [30, 60, 220]] {
            let mut pixels = Vec::new();
            for _ in 0..256 {
                pixels.extend_from_slice(&color)
            }
            w.push(&RgbFrame {
                width: 16,
                height: 16,
                pixels,
            })
            .unwrap();
        }
        w.finish().unwrap();
        let b = std::fs::read(path).unwrap();
        assert_eq!(&b[..4], b"RIFF");
        assert!(b.windows(4).filter(|x| *x == b"00dc").count() == 4);
        assert!(b.windows(4).any(|x| x == b"idx1"));
    }
}

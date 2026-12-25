//! Sends processed RGB frames to OBS's installed DirectShow virtual camera.
//! The shared-memory producer is implemented here; OBS supplies the separately
//! registered capture device used by Windows camera clients.

use open_camera_effect_core::RgbFrame;
use std::{ffi::OsStr, iter, os::windows::ffi::OsStrExt};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, SetLastError,
    },
    System::Memory::{
        CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        PAGE_READWRITE, UnmapViewOfFile,
    },
};

const NAME: &str = "OBSVirtualCamVideo";
const STARTING: u32 = 1;
const READY: u32 = 2;
const STOPPING: u32 = 3;

#[repr(C)]
struct QueueHeader {
    write_idx: u32,
    read_idx: u32,
    state: u32,
    offsets: [u32; 3],
    kind: u32,
    width: u32,
    height: u32,
    _alignment: u32,
    interval_100ns: u64,
    reserved: [u32; 8],
}

pub struct CameraOutput {
    handle: HANDLE,
    view: *mut u8,
    width: u32,
    height: u32,
    index: u32,
    interval: u64,
}

// SAFETY: the mapping and its view are used only through `&mut self`, so moving the owner
// to another thread is sound.
unsafe impl Send for CameraOutput {}

impl CameraOutput {
    pub fn start(width: u32, height: u32, fps: u32) -> Result<Self, String> {
        if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
            return Err("Camera output requires nonzero even dimensions.".into());
        }
        let interval = 10_000_000u64 / u64::from(fps.max(1));
        let frame_size = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(3))
            .map(|v| v / 2)
            .ok_or("Frame size overflow.")?;
        let slot_size = align32(frame_size + 32);
        let base = align32(std::mem::size_of::<QueueHeader>());
        let mut header = QueueHeader {
            write_idx: 0,
            read_idx: 0,
            state: STARTING,
            offsets: [0; 3],
            kind: 0,
            width,
            height,
            _alignment: 0,
            interval_100ns: interval,
            reserved: [0; 8],
        };
        for (i, offset) in header.offsets.iter_mut().enumerate() {
            *offset = (base + slot_size * i) as u32;
        }
        let bytes = (base + slot_size * 3) as u32;
        let name: Vec<u16> = OsStr::new(NAME)
            .encode_wide()
            .chain(iter::once(0))
            .collect();
        unsafe {
            SetLastError(0);
        }
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                bytes,
                name.as_ptr(),
            )
        };
        if handle.is_null() {
            return Err(format!(
                "Could not create camera bridge (Windows error {}).",
                unsafe { GetLastError() }
            ));
        }
        let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if existing {
            unsafe { CloseHandle(handle) };
            return Err(
                "Camera bridge is already in use. Close the other virtual-camera sender first."
                    .into(),
            );
        }
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, 0) }.Value as *mut u8;
        if view.is_null() {
            unsafe { CloseHandle(handle) };
            return Err(format!(
                "Could not map camera bridge (Windows error {}).",
                unsafe { GetLastError() }
            ));
        }
        unsafe {
            std::ptr::write(view as *mut QueueHeader, header);
        }
        Ok(Self {
            handle,
            view,
            width,
            height,
            index: 0,
            interval,
        })
    }

    pub fn send(&mut self, frame: &RgbFrame) -> Result<(), String> {
        if frame.width != self.width || frame.height != self.height {
            return Err("Camera size changed. Stop and restart camera output.".into());
        }
        let count = (self.width as usize) * (self.height as usize);
        let mut nv12 = vec![0u8; count + count / 2];
        for y in 0..self.height as usize {
            for x in 0..self.width as usize {
                let p = (y * self.width as usize + x) * 3;
                let r = frame.pixels[p] as f32;
                let g = frame.pixels[p + 1] as f32;
                let b = frame.pixels[p + 2] as f32;
                nv12[y * self.width as usize + x] =
                    ((0.257 * r + 0.504 * g + 0.098 * b + 16.0).round()).clamp(16.0, 235.0) as u8;
            }
        }
        let uv = count;
        for y in (0..self.height as usize).step_by(2) {
            for x in (0..self.width as usize).step_by(2) {
                let mut u = 0.0;
                let mut v = 0.0;
                for dy in 0..2 {
                    for dx in 0..2 {
                        let p = ((y + dy) * self.width as usize + x + dx) * 3;
                        let r = frame.pixels[p] as f32;
                        let g = frame.pixels[p + 1] as f32;
                        let b = frame.pixels[p + 2] as f32;
                        u += -0.148 * r - 0.291 * g + 0.439 * b + 128.0;
                        v += 0.439 * r - 0.368 * g - 0.071 * b + 128.0;
                    }
                }
                let o = uv + (y / 2) * self.width as usize + x;
                nv12[o] = (u / 4.0).round().clamp(16.0, 240.0) as u8;
                nv12[o + 1] = (v / 4.0).round().clamp(16.0, 240.0) as u8;
            }
        }
        self.index = self.index.wrapping_add(1);
        let slot = self.index as usize % 3;
        let offset = { unsafe { (*(self.view as *const QueueHeader)).offsets[slot] as usize } };
        let timestamp = self.index as u64 * self.interval;
        unsafe {
            std::ptr::copy_nonoverlapping(
                timestamp.to_le_bytes().as_ptr(),
                self.view.add(offset),
                8,
            );
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), self.view.add(offset + 32), nv12.len());
            let header = self.view as *mut QueueHeader;
            std::ptr::write_volatile(&mut (*header).write_idx, self.index);
            std::ptr::write_volatile(&mut (*header).read_idx, self.index);
            std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
            std::ptr::write_volatile(&mut (*header).state, READY);
        }
        Ok(())
    }
}
impl Drop for CameraOutput {
    fn drop(&mut self) {
        unsafe {
            std::ptr::write_volatile(&mut (*(self.view as *mut QueueHeader)).state, STOPPING);
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view as _,
            });
            CloseHandle(self.handle);
        }
    }
}
fn align32(value: usize) -> usize {
    (value + 31) & !31
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn header_matches_obs_shared_queue_layout() {
        assert_eq!(std::mem::size_of::<QueueHeader>(), 80);
        assert_eq!(align32(80), 96);
    }
    #[test]
    fn output_rejects_odd_dimensions() {
        assert!(CameraOutput::start(641, 480, 30).is_err());
    }
}

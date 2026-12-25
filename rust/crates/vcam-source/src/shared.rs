//! The frame hand-off between the app (writer) and the media source (reader): a
//! named section holding three NV12 slots, each guarded by a sequence number.
//! Everything read from it is untrusted: any interactive user can write it.

use crate::{Fit, Format, MAX_PIXELS};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};

/// Created by the frame server (LOCAL SERVICE); the app, unelevated, only opens it.
pub const MAPPING_NAME: &str = "Global\\OpenCameraFrames-v1";
/// System and LOCAL SERVICE: full. Interactive users: map for read and write.
pub const MAPPING_SDDL: &str = "D:(A;;GA;;;SY)(A;;GA;;;LS)(A;;0x0006;;;IU)";

/// The DirectShow filter's section. Created by the app in its own session (no
/// service is involved) and only read by the programs that load the filter.
pub const FILTER_MAPPING_NAME: &str = "Local\\OpenCameraFrames-v1";
/// Interactive users: read and write (a restarted app reopens the section its
/// readers keep alive). App containers, such as sandboxed browsers: read.
pub const FILTER_MAPPING_SDDL: &str =
    "D:(A;;GA;;;SY)(A;;0x0006;;;IU)(A;;0x0004;;;AC)(A;;0x0004;;;S-1-15-2-2)";

const MAGIC: u32 = 0x4D43_4E4F;
const HEADER: usize = 128;
const SLOT: usize = MAX_PIXELS as usize * 3 / 2;
const SLOTS: usize = 3;
pub const MAPPING_LEN: usize = HEADER + SLOTS * SLOT;
/// The app counts as gone after this long without a frame.
const STALE_MS: u64 = 1000;
/// The filter's delivery thread. The "/2" tells the app that this filter reads the list of
/// blocked programs; the one before it was called "open-camera-dshow".
pub const DELIVERY_THREAD: &str = "open-camera-dshow/2";
/// Processes that can be kept on the still picture at once.
pub const BLOCKS: usize = 16;

#[repr(C)]
struct Slot {
    seq: AtomicU32,
    width: AtomicU32,
    height: AtomicU32,
}

#[repr(C)]
struct Header {
    magic: AtomicU32,
    latest: AtomicU32,
    fit: AtomicU32,
    beat_ms: AtomicU64,
    slots: [Slot; SLOTS],
    /// Process ids that get the still picture; 0 is an empty place. In the part of the
    /// header an older reader never looks at.
    blocked: [AtomicU32; BLOCKS],
}

// Checked in every build, the 32-bit filter's too: frames start right after the header.
const _: () = assert!(std::mem::offset_of!(Header, blocked) == 60 && size_of::<Header>() <= HEADER);

#[derive(Clone, Copy)]
pub struct Region(*mut u8);

// SAFETY: the section is shared between processes; all access goes through atomics
// or is validated by the slot sequence number.
unsafe impl Send for Region {}

impl Region {
    /// # Safety
    /// `base` is 8-byte aligned, readable and writable for `MAPPING_LEN` bytes and
    /// outlives the region.
    pub unsafe fn new(base: *mut u8) -> Self {
        Self(base)
    }

    fn header(&self) -> &Header {
        // SAFETY: guaranteed by `new`; the header is only atomics.
        unsafe { &*self.0.cast::<Header>() }
    }

    fn data(&self, slot: usize) -> *mut u8 {
        // SAFETY: `slot < SLOTS` at every call, so this stays inside the section.
        unsafe { self.0.add(HEADER + slot * SLOT) }
    }

    pub fn set_fit(&self, fit: Fit) {
        let value = u32::from(fit == Fit::Letterbox);
        self.header().fit.store(value, Ordering::Relaxed);
    }

    pub fn fit(&self) -> Fit {
        match self.header().fit.load(Ordering::Relaxed) {
            1 => Fit::Letterbox,
            _ => Fit::Fill,
        }
    }

    /// Keeps these processes on the still picture, and nobody else. More than
    /// [`BLOCKS`] do not fit: the first ones are kept.
    pub fn set_blocked(&self, pids: &[u32]) {
        for (place, slot) in self.header().blocked.iter().enumerate() {
            slot.store(pids.get(place).copied().unwrap_or(0), Ordering::Relaxed);
        }
    }

    /// Whether this process is to get the still picture. Whatever is written there, this only
    /// looks at its own places.
    pub fn blocks(&self, pid: u32) -> bool {
        pid != 0
            && self
                .header()
                .blocked
                .iter()
                .any(|slot| slot.load(Ordering::Relaxed) == pid)
    }

    /// Publishes one frame; `fill` writes the NV12 bytes. One writer at a time.
    pub fn write(&self, format: Format, now_ms: u64, fill: impl FnOnce(&mut [u8])) {
        if !format.is_valid() {
            return;
        }
        let header = self.header();
        let next = (header.latest.load(Ordering::Relaxed) as usize % SLOTS + 1) % SLOTS;
        let Some(slot) = header.slots.get(next) else {
            return;
        };
        let seq = slot.seq.load(Ordering::Relaxed) | 1;
        slot.seq.store(seq, Ordering::Relaxed);
        fence(Ordering::Release);
        slot.width.store(format.width, Ordering::Relaxed);
        slot.height.store(format.height, Ordering::Relaxed);
        // SAFETY: a valid format fits in a slot.
        fill(unsafe { std::slice::from_raw_parts_mut(self.data(next), format.nv12_len()) });
        slot.seq.store(seq.wrapping_add(1), Ordering::Release);
        header.latest.store(next as u32, Ordering::Release);
        header.beat_ms.store(now_ms, Ordering::Release);
        header.magic.store(MAGIC, Ordering::Release);
    }

    /// Whether a frame was published within the last second.
    pub fn is_fed(&self, now_ms: u64) -> bool {
        let header = self.header();
        header.magic.load(Ordering::Acquire) == MAGIC
            && now_ms.saturating_sub(header.beat_ms.load(Ordering::Acquire)) <= STALE_MS
    }

    /// Copies the newest frame into `into` and returns its size. `None` when nobody
    /// is feeding or the frame is malformed or was overwritten while being copied.
    pub fn read(&self, now_ms: u64, into: &mut Vec<u8>) -> Option<(usize, usize)> {
        let header = self.header();
        if !self.is_fed(now_ms) {
            return None;
        }
        let latest = header.latest.load(Ordering::Acquire) as usize;
        let slot = header.slots.get(latest)?;
        let seq = slot.seq.load(Ordering::Acquire);
        let format = Format::new(
            slot.width.load(Ordering::Relaxed),
            slot.height.load(Ordering::Relaxed),
            1,
        );
        if !seq.is_multiple_of(2) || !format.is_valid() {
            return None;
        }
        into.resize(format.nv12_len(), 0);
        // SAFETY: the size was validated against the slot size.
        unsafe { std::ptr::copy_nonoverlapping(self.data(latest), into.as_mut_ptr(), into.len()) };
        fence(Ordering::Acquire);
        (slot.seq.load(Ordering::Relaxed) == seq)
            .then_some((format.width as usize, format.height as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region() -> (Vec<u64>, Region) {
        let mut memory = vec![0u64; MAPPING_LEN.div_ceil(8)];
        let region = unsafe { Region::new(memory.as_mut_ptr().cast()) };
        (memory, region)
    }
    const F: Format = Format::new(64, 64, 30);

    /// 32-bit readers and a 64-bit writer share this layout.
    #[test]
    fn layout_is_the_same_on_32_and_64_bit() {
        use std::mem::{offset_of, size_of};
        assert_eq!(size_of::<Slot>(), 12);
        assert_eq!(offset_of!(Header, latest), 4);
        assert_eq!(offset_of!(Header, beat_ms), 16);
        assert_eq!(offset_of!(Header, slots), 24);
        assert_eq!(offset_of!(Header, blocked), 60);
        // 64 before the list of blocked programs; the frames still start at `HEADER`.
        assert!(size_of::<Header>() == 128 && size_of::<Header>() <= HEADER);
        assert_eq!(MAPPING_LEN, 128 + 3 * (1920 * 1920 * 3 / 2));
    }

    #[test]
    fn newest_frame_is_read_back() {
        let (_memory, region) = region();
        let mut out = Vec::new();
        assert_eq!(region.read(0, &mut out), None);
        for n in 1..=5u8 {
            region.write(F, 100, |d| d.fill(n));
            assert_eq!(region.read(100, &mut out), Some((64, 64)));
            assert!(out.len() == F.nv12_len() && out.iter().all(|&b| b == n));
        }
        region.set_fit(Fit::Letterbox);
        assert_eq!(region.fit(), Fit::Letterbox);
    }

    #[test]
    fn only_the_listed_programs_are_blocked_and_the_frames_are_untouched() {
        let (_memory, region) = region();
        let mut out = Vec::new();
        region.write(F, 100, |d| d.fill(7));
        assert!(!region.blocks(41) && !region.blocks(0));
        region.set_blocked(&[41, 42]);
        assert!(region.blocks(41) && region.blocks(42) && !region.blocks(43));
        assert!(!region.blocks(0), "an empty place is nobody");
        // Each write replaces the whole list.
        region.set_blocked(&[43]);
        assert!(region.blocks(43) && !region.blocks(41));
        // Too many never writes past the header.
        let many: Vec<u32> = (1..=40).collect();
        region.set_blocked(&many);
        assert!(region.blocks(BLOCKS as u32) && !region.blocks(BLOCKS as u32 + 1));
        assert_eq!(region.read(100, &mut out), Some((64, 64)));
        assert!(out.iter().all(|&b| b == 7));
        // Anything else another program wrote there blocks nobody who is not listed.
        for slot in &region.header().blocked {
            slot.store(u32::MAX, Ordering::Relaxed);
        }
        assert!(!region.blocks(41) && !region.blocks(0));
    }

    #[test]
    fn stale_torn_and_hostile_data_are_refused() {
        let (_memory, region) = region();
        let mut out = Vec::new();
        region.write(F, 100, |d| d.fill(1));
        assert_eq!(region.read(100 + STALE_MS + 1, &mut out), None);
        let header = region.header();
        let slot = &header.slots[header.latest.load(Ordering::Relaxed) as usize];
        slot.seq.fetch_add(1, Ordering::Relaxed);
        assert_eq!(region.read(100, &mut out), None, "writer mid-frame");
        slot.seq.fetch_add(1, Ordering::Relaxed);
        slot.width.store(u32::MAX - 1, Ordering::Relaxed);
        assert_eq!(region.read(100, &mut out), None, "absurd size");
        header.latest.store(9, Ordering::Relaxed);
        assert_eq!(region.read(100, &mut out), None, "bad slot index");
    }
}

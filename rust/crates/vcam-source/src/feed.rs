//! What a reader shows at a given moment: the app's newest frame fitted to the
//! reader's size, or the still picture when nothing is being fed.

use crate::{Format, convert, shared::Region};

#[derive(Default)]
pub struct Picture {
    newest: Vec<u8>,
    size: Option<(usize, usize)>,
    next: Vec<u8>,
    fitted: Vec<u8>,
    still: Vec<u8>,
}

impl Picture {
    /// Tight NV12 of `format`. `region` is `None` while there is no section.
    pub fn render(&mut self, region: Option<Region>, now_ms: u64, format: Format) -> &[u8] {
        let (w, h) = (format.width as usize, format.height as usize);
        let mut fit = Default::default();
        match region {
            Some(region) => {
                fit = region.fit();
                // A torn read keeps the previous frame once; silence drops it.
                match region.read(now_ms, &mut self.next) {
                    Some(size) => {
                        std::mem::swap(&mut self.next, &mut self.newest);
                        self.size = Some(size);
                    }
                    None if !region.is_fed(now_ms) => self.size = None,
                    None => {}
                }
            }
            None => self.size = None,
        }
        match self.size {
            Some(size) => {
                self.fitted.resize(format.nv12_len(), 0);
                convert::fit_nv12(&self.newest, size, &mut self.fitted, (w, h), fit);
                &self.fitted
            }
            None => {
                if self.still.len() != format.nv12_len() {
                    self.still = vec![0; format.nv12_len()];
                    convert::still(w, h, &mut self.still);
                }
                &self.still
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::MAPPING_LEN;

    #[test]
    fn live_frames_then_the_still_picture() {
        let mut memory = vec![0u64; MAPPING_LEN.div_ceil(8)];
        let region = unsafe { Region::new(memory.as_mut_ptr().cast()) };
        let format = Format::new(64, 64, 30);
        let mut picture = Picture::default();
        let still = picture.render(None, 0, format).to_vec();
        region.write(format, 100, |d| d.fill(9));
        assert!(
            picture
                .render(Some(region), 100, format)
                .iter()
                .all(|&b| b == 9)
        );
        assert_eq!(picture.render(Some(region), 5000, format), still);
    }
}

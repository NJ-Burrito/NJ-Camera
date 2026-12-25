//! The camera's own controls (IAMCameraControl and IAMVideoProcAmp). Only the ones the driver
//! answers for are listed. Never used with `--demo`.

use super::DeviceControl;

const AUTO: i32 = 1;
const MANUAL: i32 = 2;
/// Ids of IAMVideoProcAmp properties are kept apart from the camera control ones.
const AMP: u32 = 100;

const CAMERA: [(i32, &str); 7] = [
    (6, "Focus"),
    (4, "Shutter"),
    (5, "Iris"),
    (3, "Lens zoom"),
    (0, "Pan"),
    (1, "Tilt"),
    (2, "Roll"),
];
const PICTURE: [(i32, &str); 9] = [
    (9, "Gain"),
    (8, "Backlight"),
    (7, "White balance"),
    (0, "Brightness"),
    (1, "Contrast"),
    (2, "Hue"),
    (3, "Saturation"),
    (4, "Sharpness"),
    (5, "Gamma"),
];

fn flags(auto: bool) -> i32 {
    if auto { AUTO } else { MANUAL }
}

/// Exposure is a power of two in seconds; everything else is a plain number.
pub fn format(control: &DeviceControl) -> String {
    match (control.name, control.value) {
        ("Shutter", v) if v < 0 => format!("1/{}", 1u64 << v.unsigned_abs().min(20)),
        ("Shutter", v) => format!("{} s", 1u64 << v.min(20)),
        (_, v) => v.to_string(),
    }
}

#[cfg(windows)]
pub use win::{list, set};

#[cfg(windows)]
mod win {
    use super::*;
    use windows::{
        Win32::{
            Media::{
                DirectShow::{IAMCameraControl, IAMVideoProcAmp},
                MediaFoundation::*,
            },
            System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree},
        },
        core::{Interface, PWSTR, Result},
    };

    /// Opens the named camera for its controls only; it does not start a stream.
    fn open(name: &str) -> Result<IMFMediaSource> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1)?;
            let attributes = attributes.ok_or(windows::core::Error::empty())?;
            attributes.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )?;
            let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0;
            MFEnumDeviceSources(&attributes, &mut list, &mut count)?;
            let mut found = None;
            for i in 0..count as usize {
                let Some(device) = (*list.add(i)).take() else {
                    continue;
                };
                let mut text = PWSTR::null();
                let mut length = 0;
                if found.is_none()
                    && device
                        .GetAllocatedString(
                            &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
                            &mut text,
                            &mut length,
                        )
                        .is_ok()
                {
                    if text.to_string().is_ok_and(|n| n == name) {
                        found = Some(device.ActivateObject::<IMFMediaSource>());
                    }
                    CoTaskMemFree(Some(text.0.cast()));
                }
            }
            CoTaskMemFree(Some(list.cast()));
            found.unwrap_or_else(|| Err(windows::core::Error::empty()))
        }
    }

    pub fn list(name: &str) -> Vec<DeviceControl> {
        let Ok(source) = open(name) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let camera = source.cast::<IAMCameraControl>().ok();
        let picture = source.cast::<IAMVideoProcAmp>().ok();
        macro_rules! read {
            ($api:expr, $table:expr, $offset:expr) => {
                if let Some(api) = &$api {
                    for (property, name) in $table {
                        let (mut min, mut max, mut step, mut def, mut caps) = (0, 0, 0, 0, 0);
                        let (mut value, mut flag) = (0, 0);
                        let ok = unsafe {
                            api.GetRange(
                                property, &mut min, &mut max, &mut step, &mut def, &mut caps,
                            )
                            .is_ok()
                                && api.Get(property, &mut value, &mut flag).is_ok()
                        };
                        if ok && max > min {
                            found.push(DeviceControl {
                                id: property as u32 + $offset,
                                name,
                                min,
                                max,
                                step: step.max(1),
                                value,
                                auto: flag & AUTO != 0,
                                can_auto: caps & AUTO != 0,
                                // A driver that gives a value outside its own range gave none.
                                default: (min..=max).contains(&def).then_some(def),
                            });
                        }
                    }
                }
            };
        }
        read!(camera, CAMERA, 0);
        read!(picture, PICTURE, AMP);
        unsafe {
            let _ = source.Shutdown();
        }
        found
    }

    pub fn set(name: &str, id: u32, value: i32, auto: bool) -> std::result::Result<(), String> {
        let apply = || -> Result<()> {
            let source = open(name)?;
            let done = unsafe {
                if id >= AMP {
                    source
                        .cast::<IAMVideoProcAmp>()?
                        .Set((id - AMP) as i32, value, flags(auto))
                } else {
                    source
                        .cast::<IAMCameraControl>()?
                        .Set(id as i32, value, flags(auto))
                }
            };
            unsafe {
                let _ = source.Shutdown();
            }
            done
        };
        apply().map_err(|e| format!("The webcam refused that setting ({e})."))
    }
}

#[cfg(not(windows))]
pub fn list(_: &str) -> Vec<DeviceControl> {
    Vec::new()
}
#[cfg(not(windows))]
pub fn set(_: &str, _: u32, _: i32, _: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_and_shutter_text() {
        assert_eq!((flags(true), flags(false)), (1, 2));
        let mut c = DeviceControl {
            id: 4,
            name: "Shutter",
            min: -11,
            max: 0,
            step: 1,
            value: -6,
            auto: false,
            can_auto: true,
            default: None,
        };
        assert_eq!(format(&c), "1/64");
        c.value = 1;
        assert_eq!(format(&c), "2 s");
        c.name = "Gain";
        assert_eq!(format(&c), "1");
    }
}

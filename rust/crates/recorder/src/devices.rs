//! Which microphone belongs to a webcam: the one in the same device container.

use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPKEY_Device_FriendlyName, DEVPROPTYPE,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::core::{GUID, HSTRING, w};

use crate::{MicState, Microphone};

/// Windows' containers for "part of the computer" and "none": shared by unrelated devices.
const NOT_A_DEVICE: [GUID; 2] = [
    GUID::from_u128(0x00000000_0000_0000_ffff_ffffffffffff),
    GUID::from_u128(0),
];

fn pick(camera: Option<GUID>, mics: Vec<(GUID, Microphone)>, blocked: bool) -> MicState {
    let Some(camera) = camera.filter(|c| !NOT_A_DEVICE.contains(c)) else {
        return MicState::None;
    };
    match mics.into_iter().find(|(container, _)| *container == camera) {
        None => MicState::None,
        Some(_) if blocked => MicState::Blocked,
        Some((_, mic)) => MicState::Available(mic),
    }
}

/// `\\?\usb#vid_1&pid_2#6&3&0&0000#{class}\global` -> `usb\vid_1&pid_2\6&3&0&0000`; an instance id stays.
fn instance_id(link: &str) -> String {
    match link.strip_prefix(r"\\?\") {
        Some(path) => path.split("#{").next().unwrap_or(path).replace('#', r"\"),
        None => link.to_owned(),
    }
}

fn camera_container(link: &str) -> Option<GUID> {
    let id = HSTRING::from(instance_id(link));
    let mut node = 0;
    let mut kind = DEVPROPTYPE::default();
    let mut guid = GUID::zeroed();
    let mut size = size_of::<GUID>() as u32;
    unsafe {
        if CM_Locate_DevNodeW(&mut node, &id, CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        let result = CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_ContainerId,
            &mut kind,
            Some((&raw mut guid).cast()),
            &mut size,
            0,
        );
        (result == CR_SUCCESS).then_some(guid)
    }
}

/// Active capture endpoints: only their ids and properties are read, none is opened.
fn microphones() -> windows::core::Result<Vec<(GUID, Microphone)>> {
    let mut found = Vec::new();
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let list = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for index in 0..list.GetCount()? {
            let device = list.Item(index)?;
            let raw = device.GetId()?;
            let id = raw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(raw.0.cast()));
            let store = device.OpenPropertyStore(STGM_READ)?;
            let key = |k: windows::Win32::Foundation::DEVPROPKEY| PROPERTYKEY {
                fmtid: k.fmtid,
                pid: k.pid,
            };
            let container = store.GetValue(&key(DEVPKEY_Device_ContainerId))?;
            let guid = container.Anonymous.Anonymous.Anonymous.puuid;
            if guid.is_null() {
                continue;
            }
            let name = store
                .GetValue(&key(DEVPKEY_Device_FriendlyName))?
                .to_string();
            found.push((*guid, Microphone { id, name }));
        }
    }
    Ok(found)
}

fn blocked() -> bool {
    const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
    let desktop_apps = format!(r"{STORE}\NonPackaged");
    [
        (HKEY_LOCAL_MACHINE, STORE),
        (HKEY_CURRENT_USER, STORE),
        (HKEY_CURRENT_USER, &desktop_apps),
    ]
    .into_iter()
    .any(|(root, key)| {
        let mut text = [0u16; 16];
        let mut size = size_of_val(&text) as u32;
        let result = unsafe {
            RegGetValueW(
                root,
                &HSTRING::from(key),
                w!("Value"),
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        result.is_ok() && String::from_utf16_lossy(&text).starts_with("Deny")
    })
}

pub fn webcam_microphone(camera: &str) -> MicState {
    // Its own thread, so the caller's COM mode does not matter.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let Ok(_platform) = crate::mux::Platform::new() else {
                    return MicState::None;
                };
                pick(
                    camera_container(camera),
                    microphones().unwrap_or_default(),
                    blocked(),
                )
            })
            .join()
            .unwrap_or(MicState::None)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mic(container: u128, name: &str) -> (GUID, Microphone) {
        (
            GUID::from_u128(container),
            Microphone {
                id: name.into(),
                name: name.into(),
            },
        )
    }

    #[test]
    fn only_the_same_physical_device_matches() {
        let camera = Some(GUID::from_u128(7));
        let mics = || vec![mic(3, "desk mic"), mic(7, "webcam mic")];
        assert!(
            matches!(pick(camera, mics(), false), MicState::Available(m) if m.name == "webcam mic")
        );
        assert!(matches!(pick(camera, mics(), true), MicState::Blocked));
        assert!(matches!(
            pick(camera, vec![mic(3, "desk mic")], false),
            MicState::None
        ));
        assert!(matches!(
            pick(camera, vec![mic(3, "desk mic")], true),
            MicState::None
        ));
        assert!(matches!(pick(None, mics(), false), MicState::None));
        // a software camera and a software microphone share the "no container" value
        for shared in NOT_A_DEVICE {
            assert!(matches!(
                pick(Some(shared), vec![mic(shared.to_u128(), "virtual")], false),
                MicState::None
            ));
        }
    }

    #[test]
    fn symbolic_link_becomes_instance_id() {
        let link = r"\\?\usb#vid_1d6c&pid_1278&mi_00#6&51dabfb&0&0000#{e5323777-f976-4f5b-9b55-b94699c46e44}\global";
        assert_eq!(
            instance_id(link),
            r"usb\vid_1d6c&pid_1278&mi_00\6&51dabfb&0&0000"
        );
        assert_eq!(instance_id(r"USB\VID_1\2"), r"USB\VID_1\2");
    }
}

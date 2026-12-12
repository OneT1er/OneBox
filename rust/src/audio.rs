use crate::prefs;
use windows::Win32::{
    Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
    Media::Audio::{Endpoints::IAudioEndpointVolume, *},
    System::Com::{
        StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
        *,
    },
};
use windows_core::{
    GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR, Result, interface,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub hotkey: Option<u32>,
}

pub struct Audio {
    enumerator: IMMDeviceEnumerator,
    endpoint: Option<IAudioEndpointVolume>,
    current: String,
}

pub fn take_string(s: PWSTR) -> String {
    unsafe {
        let text = s.to_string().unwrap_or_default();
        CoTaskMemFree(Some(s.0.cast()));
        text
    }
}
pub fn friendly_name(device: &IMMDevice) -> Result<String> {
    unsafe {
        let props = device.OpenPropertyStore(STGM_READ)?;
        let mut value = props.GetValue(&PKEY_Device_FriendlyName)?;
        let name = PropVariantToStringAlloc(&value);
        let _ = PropVariantClear(&mut value);
        name.map(take_string)
    }
}

impl Audio {
    pub fn new() -> Result<Self> {
        let enumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        Ok(Self {
            enumerator,
            endpoint: None,
            current: String::new(),
        })
    }

    pub fn refresh(&mut self) -> Result<Vec<Device>> {
        let mut devices = self.all_devices()?;
        devices.retain(|d| !prefs::hidden(&d.name));
        Ok(devices)
    }
    pub fn all_devices(&mut self) -> Result<Vec<Device>> {
        let mut devices = vec![];
        unsafe {
            let default = self
                .enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok();
            self.current = default
                .as_ref()
                .and_then(|d| d.GetId().ok())
                .map(take_string)
                .unwrap_or_default();
            self.endpoint = default.and_then(|d| d.Activate(CLSCTX_ALL, None).ok());
            let list = self
                .enumerator
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                let Ok(d) = list.Item(i) else { continue };
                let Ok(name) = friendly_name(&d) else {
                    continue;
                };
                let id = take_string(d.GetId()?);
                let hotkey = prefs::device_key(&name);
                devices.push(Device {
                    active: id == self.current,
                    id,
                    name,
                    hotkey,
                });
            }
        }
        Ok(devices)
    }
    pub fn volume(&self) -> Option<(u32, bool)> {
        let e = self.endpoint.as_ref()?;
        unsafe {
            Some((
                (e.GetMasterVolumeLevelScalar().ok()? * 100.).round() as u32,
                e.GetMute().ok()?.as_bool(),
            ))
        }
    }
    pub fn set_volume(&self, level: u32) -> Result<()> {
        if let Some(e) = &self.endpoint {
            unsafe { e.SetMasterVolumeLevelScalar(level.min(100) as f32 / 100., std::ptr::null())? }
        }
        Ok(())
    }
    pub fn toggle_mute(&self) -> Result<()> {
        if let Some(e) = &self.endpoint {
            unsafe { e.SetMute(!e.GetMute()?.as_bool(), std::ptr::null())? }
        }
        Ok(())
    }
}

// The same undocumented Core Audio policy boundary as AudioDevices.cs.
// windows-core generates the COM binding. Do not index a COM vtable by hand.
#[interface("568b9108-44bf-40b4-9006-86afe5b5a620")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self, id: PCWSTR, format: *mut *mut WAVEFORMATEX) -> HRESULT;
    fn get_device_format(
        &self,
        id: PCWSTR,
        default: i32,
        format: *mut *mut WAVEFORMATEX,
    ) -> HRESULT;
    fn set_device_format(
        &self,
        id: PCWSTR,
        format: *mut WAVEFORMATEX,
        endpoint: *mut WAVEFORMATEX,
    ) -> HRESULT;
    fn get_processing_period(
        &self,
        id: PCWSTR,
        default: i32,
        period: *mut i64,
        min: *mut i64,
    ) -> HRESULT;
    fn set_processing_period(&self, id: PCWSTR, period: *mut i64) -> HRESULT;
    fn get_share_mode(&self, id: PCWSTR, mode: *mut std::ffi::c_void) -> HRESULT;
    fn set_share_mode(&self, id: PCWSTR, mode: *mut std::ffi::c_void) -> HRESULT;
    fn get_property_value(
        &self,
        id: PCWSTR,
        fx: i32,
        key: *const std::ffi::c_void,
        value: *mut std::ffi::c_void,
    ) -> HRESULT;
    fn set_property_value(
        &self,
        id: PCWSTR,
        fx: i32,
        key: *const std::ffi::c_void,
        value: *const std::ffi::c_void,
    ) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
}

pub fn activate(id: &str) -> Result<()> {
    let client = GUID::from_u128(0x294935ce_f637_4e7c_a41b_ab255460b862);
    let id = HSTRING::from(id);
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&client, None, CLSCTX_ALL)?;
        let statuses = [eConsole, eMultimedia, eCommunications]
            .map(|role| policy.set_default_endpoint(PCWSTR(id.as_ptr()), role.0));
        for status in statuses {
            status.ok()?;
        }
    }
    Ok(())
}

//! Host LibreHardwareMonitor only in the short-lived sensor helper.
use super::{Reading, Result, Scope};
use libloading::Library;
use onebox::wire::Sensor;
use std::{ffi::c_void, path::Path, ptr};
use windows::core::{HSTRING, PCWSTR, w};

type Ptr = *mut c_void;
type GetHost = unsafe extern "system" fn(*mut u16, *mut usize, *const c_void) -> i32;
type Init = unsafe extern "C" fn(*const u16, *const c_void, *mut Ptr) -> i32;
type GetDelegate = unsafe extern "C" fn(Ptr, i32, *mut Ptr) -> i32;
type Close = unsafe extern "C" fn(Ptr) -> i32;
type Load =
    unsafe extern "system" fn(*const u16, *const u16, *const u16, *const u16, Ptr, *mut Ptr) -> i32;
type Emit = unsafe extern "system" fn(Ptr, PCWSTR, PCWSTR, PCWSTR, PCWSTR, f32);
type Poll = unsafe extern "system" fn(i32, Ptr, Option<Emit>) -> i32;
const LOAD_ASSEMBLY_AND_GET_FUNCTION_POINTER: i32 = 5;

pub struct Provider {
    poll: Poll,
    _host: Library,
}
unsafe extern "system" fn collect(
    ctx: Ptr,
    kind: PCWSTR,
    hardware: PCWSTR,
    ty: PCWSTR,
    name: PCWSTR,
    value: f32,
) {
    if ctx.is_null() || [kind, hardware, ty, name].iter().any(|x| x.is_null()) {
        return;
    }
    // Borrowed UTF-16 strings are pinned for this synchronous callback only.
    unsafe {
        let sensor_type = ty.to_string().unwrap_or_default();
        if !matches!(sensor_type.as_str(), "Temperature" | "Control" | "Fan") {
            return;
        }
        let sensor = Sensor {
            hardware_type: kind.to_string().unwrap_or_default(),
            hardware_name: hardware.to_string().unwrap_or_default(),
            sensor_type,
            sensor_name: name.to_string().unwrap_or_default(),
        };
        (*ctx.cast::<Vec<Reading>>()).push(Reading { sensor, value });
    }
}

impl Provider {
    pub fn new(folder: &Path) -> Result<Self> {
        // Resolve the installed runtime with Microsoft's nethost and use the
        // .runtimeconfig.json and .deps.json shipped beside the binding.
        unsafe {
            let net = Library::new(folder.join("nethost.dll"))?;
            let get = *net.get::<GetHost>(b"get_hostfxr_path")?;
            let mut path = vec![0u16; 32768];
            let mut len = path.len();
            if get(path.as_mut_ptr(), &mut len, ptr::null()) != 0 || len < 2 || len > path.len() {
                return Err("缺少 .NET 10 x64 运行时".into());
            }
            let fxr = String::from_utf16(&path[..len - 1])?;
            if !Path::new(&fxr).is_absolute() {
                return Err("无效的运行时路径".into());
            }
            let host = Library::new(fxr)?;
            let init = *host.get::<Init>(b"hostfxr_initialize_for_runtime_config")?;
            let delegate = *host.get::<GetDelegate>(b"hostfxr_get_runtime_delegate")?;
            let close = *host.get::<Close>(b"hostfxr_close")?;
            let config = HSTRING::from(folder.join("OneBox.Lhm.runtimeconfig.json").as_os_str());
            let mut context = ptr::null_mut();
            let status = init(config.as_ptr(), ptr::null(), &mut context);
            if status < 0 || context.is_null() {
                return Err(format!("hostfxr init {status:#x}").into());
            }
            let mut function = ptr::null_mut();
            let status = delegate(
                context,
                LOAD_ASSEMBLY_AND_GET_FUNCTION_POINTER,
                &mut function,
            );
            close(context);
            if status < 0 || function.is_null() {
                return Err(format!("hostfxr delegate {status:#x}").into());
            }
            let load = std::mem::transmute::<Ptr, Load>(function);
            let assembly = HSTRING::from(folder.join("OneBox.Lhm.dll").as_os_str());
            let mut poll = ptr::null_mut();
            // UNMANAGEDCALLERSONLY_METHOD from coreclr_delegates.h.
            let status = load(
                assembly.as_ptr(),
                w!("OneBox.Lhm.Bridge, OneBox.Lhm").0,
                w!("Poll").0,
                usize::MAX as *const u16,
                ptr::null_mut(),
                &mut poll,
            );
            if status != 0 || poll.is_null() {
                return Err(format!("LibreHardwareMonitor bridge {status:#x}").into());
            }
            let poll = std::mem::transmute::<Ptr, Poll>(poll);
            if poll(0, ptr::null_mut(), None) < 0 {
                return Err("无法加载传感器库".into());
            }
            Ok(Self { poll, _host: host })
        }
    }
    pub fn read(&mut self, scope: Scope, rows: &mut Vec<Reading>) -> Result<()> {
        rows.clear();
        let status = unsafe {
            (self.poll)(
                scope as i32,
                (rows as *mut Vec<Reading>).cast(),
                Some(collect),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err("硬件读取失败".into())
        }
    }
}
impl Drop for Provider {
    fn drop(&mut self) {
        unsafe {
            (self.poll)(2, ptr::null_mut(), None);
        }
    }
}

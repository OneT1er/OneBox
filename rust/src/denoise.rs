//! OneMic Quality runs in a separate process. The native inference thread
//! must never outlive its backing DLL or its connected ports.
//! This program is meant to be started with binary stdin and stdout pipes.
#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("The pinned LADSPA plugin requires Windows x64.");

use std::{
    ffi::{CStr, c_char, c_void},
    fs::File,
    io::{self, ErrorKind, Read, Write},
    os::windows::{ffi::OsStrExt, io::AsHandle},
};

type Handle = *mut c_void;
type Get = unsafe extern "C" fn(u32) -> *const Descriptor;
type Create = unsafe extern "C" fn(*const Descriptor, u32) -> Handle;
type Connect = unsafe extern "C" fn(Handle, u32, *mut f32);
type Activate = unsafe extern "C" fn(Handle);
type Run = unsafe extern "C" fn(Handle, u32);

// Windows C unsigned long is 32 bits. Only fields through 'run' are used.
#[repr(C)]
struct Descriptor {
    id: u32,
    label: *const c_char,
    properties: u32,
    name: *const c_char,
    maker: *const c_char,
    copyright: *const c_char,
    port_count: u32,
    ports: *const c_void,
    names: *const c_void,
    hints: *const c_void,
    implementation: *mut c_void,
    create: Option<Create>,
    connect: Option<Connect>,
    activate: Option<Activate>,
    run: Option<Run>,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(path: *const u16, reserved: Handle, flags: u32) -> Handle;
    fn GetProcAddress(module: Handle, name: *const c_char) -> *const c_void;
}

const N: usize = 480;
const BYTES: usize = N * size_of::<f32>();

struct Plugin {
    instance: Handle,
    run: Run,
    input: *mut f32,
    output: *mut f32,
    attenuation: *mut f32,
}

fn load() -> io::Result<Result<Plugin, u8>> {
    let path = std::env::current_exe()?
        .with_file_name("AudioStudio")
        .join("Native")
        .join("deep_filter_ladspa.dll");
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: exact upstream v0.5.6 C ABI used by DeepFilterDenoiser.cs.
    // The DLL owns a thread, so the module and connected buffers stay alive
    // until this single-purpose process exits. Never unload the DLL in-process.
    unsafe {
        let module = LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0x100 | 0x800);
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        let symbol = GetProcAddress(module, c"ladspa_descriptor".as_ptr());
        if symbol.is_null() {
            return Err(io::Error::last_os_error());
        }
        let get = std::mem::transmute::<*const c_void, Get>(symbol);
        let Some(desc) = get(0).as_ref() else {
            return Ok(Err(2));
        };
        if desc.port_count != 8
            || desc.label.is_null()
            || CStr::from_ptr(desc.label) != c"deep_filter_mono"
        {
            return Ok(Err(2));
        }
        let (Some(create), Some(connect), Some(run)) = (desc.create, desc.connect, desc.run) else {
            return Ok(Err(2));
        };
        let instance = create(desc, 48000);
        if instance.is_null() {
            return Ok(Err(3));
        }

        let input = Box::into_raw(Box::new([0.0f32; N])).cast::<f32>();
        let output = Box::into_raw(Box::new([0.0f32; N])).cast::<f32>();
        let controls = Box::into_raw(Box::new([100f32, -15., 35., 35., 1., 0.])).cast::<f32>();
        connect(instance, 0, input);
        connect(instance, 1, output);
        for i in 0..6 {
            connect(instance, i + 2, controls.add(i as usize));
        }
        if let Some(activate) = desc.activate {
            activate(instance);
        }
        Ok(Ok(Plugin {
            instance,
            run,
            input,
            output,
            attenuation: controls,
        }))
    }
}

pub fn worker() -> io::Result<u8> {
    let plugin = match load()? {
        Ok(p) => p,
        Err(code) => return Ok(code),
    };
    // Bypass line buffering: a sample may contain arbitrary newline bytes.
    let mut input = File::from(io::stdin().as_handle().try_clone_to_owned()?);
    let mut output = File::from(io::stdout().as_handle().try_clone_to_owned()?);
    output.write_all(&(N as u32).to_le_bytes())?;
    let mut packet = [0u8; BYTES + 4];
    loop {
        if let Err(e) = input.read_exact(&mut packet) {
            return match e.kind() {
                ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe => Ok(0),
                _ => Err(e),
            };
        }
        let strength = f32::from_le_bytes(packet[..4].try_into().unwrap());
        if !strength.is_finite() {
            return Ok(4);
        }
        // SAFETY: connected ports each hold N aligned little-endian f32s.
        // LADSPA accesses these port buffers synchronously during run().
        unsafe {
            plugin.attenuation.write(strength.clamp(0., 1.) * 100.);
            std::ptr::copy_nonoverlapping(packet[4..].as_ptr(), plugin.input.cast::<u8>(), BYTES);
            (plugin.run)(plugin.instance, N as u32);
            output.write_all(std::slice::from_raw_parts(
                plugin.output.cast::<u8>(),
                BYTES,
            ))?;
        }
    }
}

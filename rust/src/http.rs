use std::{ffi::c_void, ptr, time::Instant};
use windows::{
    Foundation::Uri,
    Win32::{Foundation::*, Networking::WinHttp::*},
    core::{Error, HSTRING, Result, w},
};

pub struct Http(pub *mut c_void);
impl Http {
    pub fn new(handle: *mut c_void) -> Result<Self> {
        if handle.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

pub fn web_uri(value: &str) -> Option<Uri> {
    if value.contains(['\0', '\\', '|']) || value.len() > 8192 {
        return None;
    }
    let uri = Uri::CreateUri(&HSTRING::from(value)).ok()?;
    (matches!(
        uri.SchemeName().ok()?.to_string().as_str(),
        "https" | "http"
    ) && !uri.Host().ok()?.is_empty()
        && uri.UserName().ok()?.is_empty()
        && uri.Password().ok()?.is_empty())
    .then_some(uri)
}

// Anonymous GET for public assets. Do not share the translation client's headers.
pub fn get(uri: &Uri, limit: usize, deadline: Instant) -> Result<(Uri, Vec<u8>)> {
    let timeout = deadline
        .saturating_duration_since(Instant::now())
        .as_millis()
        .min(3000) as i32;
    if timeout == 0 {
        return Err(Error::from(E_ABORT));
    }
    let secure = uri.SchemeName()? == "https";
    let port = u16::try_from(uri.Port()?).map_err(|_| Error::from(E_INVALIDARG))?;
    let resource = HSTRING::from(format!("{}{}", uri.Path()?, uri.Query()?));
    unsafe {
        let session = Http::new(WinHttpOpen(
            &HSTRING::from(concat!("OneBox/", env!("CARGO_PKG_VERSION"))),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        ))?;
        WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout)?;
        let conn = Http::new(WinHttpConnect(session.0, &uri.Host()?, port, 0))?;
        let req = Http::new(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            &resource,
            None,
            None,
            ptr::null(),
            if secure {
                WINHTTP_FLAG_SECURE
            } else {
                Default::default()
            },
        ))?;
        WinHttpSetOption(
            Some(req.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&(WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION).to_ne_bytes()),
        )?;
        WinHttpSendRequest(req.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(req.0, ptr::null_mut())?;
        let mut code = 0u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            None,
            Some((&raw mut code).cast()),
            &mut 4,
            ptr::null_mut(),
        )?;
        if !(200..300).contains(&code) {
            return Err(Error::from(E_FAIL));
        }
        let mut url = [0u16; 8193];
        let mut size = size_of_val(&url) as u32;
        WinHttpQueryOption(
            req.0,
            WINHTTP_OPTION_URL,
            Some(url.as_mut_ptr().cast()),
            &mut size,
        )?;
        let final_url =
            String::from_utf16_lossy(&url[..url.iter().position(|&c| c == 0).unwrap_or(url.len())]);
        let base = web_uri(&final_url).ok_or_else(|| Error::from(E_INVALIDARG))?;
        let mut data = Vec::new();
        let mut buf = [0u8; 16384];
        while Instant::now() < deadline {
            let mut n = 0;
            WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n)?;
            if n == 0 {
                return Ok((base, data));
            }
            if data.len() + n as usize > limit {
                break;
            }
            data.extend_from_slice(&buf[..n as usize]);
        }
        Err(Error::from(E_ABORT))
    }
}

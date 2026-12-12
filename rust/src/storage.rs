use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::*,
        Security::Cryptography::*,
        Storage::FileSystem::*,
        System::Com::{CoCreateGuid, CoTaskMemFree},
        UI::Shell::*,
    },
    core::{Error, HSTRING, PCWSTR, PWSTR, Result},
};

pub fn local_data() -> Result<PathBuf> {
    known_folder(&FOLDERID_LocalAppData)
}
pub fn known_folder(id: &windows::core::GUID) -> Result<PathBuf> {
    unsafe {
        let wide = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        use std::os::windows::ffi::OsStringExt;
        let path = PathBuf::from(std::ffi::OsString::from_wide(wide.as_wide()));
        CoTaskMemFree(Some(wide.0.cast()));
        Ok(path)
    }
}

pub fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    atomic_stream(path, |file| file.write_all(data))
}
pub fn atomic_stream(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> Result<()> {
    let parent = path.parent().ok_or_else(|| Error::from(E_INVALIDARG))?;
    fs::create_dir_all(parent)?;
    let id = unsafe { CoCreateGuid()? };
    let temp = parent.join(format!(".{id:?}.tmp"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| {
        write(&mut file)?;
        file.sync_all()?;
        drop(file);
        unsafe {
            MoveFileExW(
                &HSTRING::from(temp.as_os_str()),
                &HSTRING::from(path.as_os_str()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn dpapi(data: &[u8], entropy: &[u8], protect: bool) -> Result<Vec<u8>> {
    let blob = |v: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: v.len() as u32,
        pbData: v.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(
                &blob(data),
                PCWSTR::null(),
                Some(&blob(entropy)),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )?;
        } else {
            CryptUnprotectData(
                &blob(data),
                None,
                Some(&blob(entropy)),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )?;
        }
        let mut data = Vec::new();
        if !out.pbData.is_null() {
            data.extend_from_slice(std::slice::from_raw_parts(out.pbData, out.cbData as usize));
            let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        }
        Ok(data)
    }
}
pub fn protect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
    dpapi(data, entropy, true)
}
pub fn unprotect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
    dpapi(data, entropy, false)
}

pub fn encode(data: &[u8]) -> Result<String> {
    let mut len = 0;
    let flags = CRYPT_STRING(CRYPT_STRING_BASE64.0 | CRYPT_STRING_NOCRLF);
    unsafe {
        CryptBinaryToStringW(data, flags, None, &mut len).ok()?;
        let mut wide = vec![0u16; len as usize];
        CryptBinaryToStringW(data, flags, Some(PWSTR(wide.as_mut_ptr())), &mut len).ok()?;
        Ok(String::from_utf16_lossy(&wide[..len as usize])
            .trim_end_matches('\0')
            .to_owned())
    }
}
pub fn decode(data: &str) -> Result<Vec<u8>> {
    let wide: Vec<_> = data.encode_utf16().collect();
    let mut len = 0;
    unsafe {
        CryptStringToBinaryW(&wide, CRYPT_STRING_BASE64, None, &mut len, None, None)?;
        let mut bytes = vec![0; len as usize];
        CryptStringToBinaryW(
            &wide,
            CRYPT_STRING_BASE64,
            Some(bytes.as_mut_ptr()),
            &mut len,
            None,
            None,
        )?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64_matches_dotnet() {
        assert_eq!(encode(b"onebox!").unwrap(), "b25lYm94IQ==");
        assert_eq!(decode("b25lYm94IQ==").unwrap(), b"onebox!");
    }
    #[test]
    fn atomic_replace_never_leaves_temp_file() {
        let dir =
            std::env::temp_dir().join(format!("OneBox-{:?}", unsafe { CoCreateGuid().unwrap() }));
        let file = dir.join("历史.txt");
        atomic_write(&file, b"one").unwrap();
        atomic_write(&file, b"two").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

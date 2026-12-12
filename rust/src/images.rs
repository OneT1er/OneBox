//! WIC conversions for clipboard, screenshots and image translation.
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, Imaging::*},
        System::{
            Com::{StructuredStorage::*, *},
            Memory::*,
        },
    },
    core::{Error, Result},
};

const MAX_BYTES: usize = 256 * 1024 * 1024;

fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

pub fn thumbnail(data: &[u8], max: u32) -> Result<IWICBitmap> {
    decode(data, max, false)
}
pub fn site_icon(data: &[u8]) -> Result<IWICBitmap> {
    decode(data, 36, true)
}
fn decode(data: &[u8], max: u32, site: bool) -> Result<IWICBitmap> {
    if data.is_empty() || data.len() > MAX_BYTES {
        return Err(Error::from(E_INVALIDARG));
    }
    unsafe {
        let wic = factory()?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(data)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = if site {
            let mut best = None;
            let mut rank = u32::MAX;
            for i in 0..decoder.GetFrameCount()?.min(32) {
                let Ok(frame) = decoder.GetFrame(i) else {
                    continue;
                };
                let (mut width, mut height) = (0, 0);
                if frame.GetSize(&mut width, &mut height).is_err()
                    || width.min(height) < 8
                    || width.max(height) > 2048
                {
                    continue;
                }
                let score = width.abs_diff(32) + height.abs_diff(32);
                if score < rank {
                    best = Some(frame);
                    rank = score;
                }
            }
            best.ok_or_else(|| Error::from(E_INVALIDARG))?
        } else {
            decoder.GetFrame(0)?
        };
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w as u64 * h as u64 > MAX_BYTES as u64 / 4 {
            return Err(Error::from(E_INVALIDARG));
        }
        let factor = (max as f64 / w.max(h) as f64).min(1.);
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(
            &frame,
            ((w as f64 * factor) as u32).max(1),
            ((h as f64 * factor) as u32).max(1),
            WICBitmapInterpolationModeFant,
        )?;
        let pixels = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &scaler)?;
        // Own the decoded pixels before the source buffer is released.
        wic.CreateBitmapFromSource(&pixels, WICBitmapCacheOnLoad)
    }
}

pub fn copy_global(memory: HGLOBAL) -> Result<Vec<u8>> {
    unsafe {
        let len = GlobalSize(memory);
        if len == 0 || len > MAX_BYTES {
            return Err(Error::from(E_INVALIDARG));
        }
        let data = GlobalLock(memory);
        if data.is_null() {
            return Err(Error::from_thread());
        }
        let result = std::slice::from_raw_parts(data.cast(), len).to_vec();
        let _ = GlobalUnlock(memory);
        Ok(result)
    }
}

pub fn png_from_bitmap(bitmap: HBITMAP) -> Result<Vec<u8>> {
    unsafe {
        let wic = factory()?;
        let source =
            wic.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapIgnoreAlpha)?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(|| Error::from(E_FAIL))?;
        frame.Initialize(None)?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(&source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        let mut bytes = copy_global(GetHGlobalFromStream(&stream)?)?;
        bytes.truncate(stat.cbSize as usize);
        Ok(bytes)
    }
}

pub fn dib_from_image(data: &[u8]) -> Result<Vec<u8>> {
    unsafe {
        let wic = factory()?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(data)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let pixels = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame)?;
        let (mut width, mut height) = (0, 0);
        pixels.GetSize(&mut width, &mut height)?;
        let len = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .filter(|n| *n > 0 && *n as usize <= MAX_BYTES)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        // CF_DIB accepts a top-down, uncompressed, 32bpp BITMAPINFOHEADER.
        let mut dib = Vec::with_capacity(len as usize + 40);
        for value in [
            40,
            width,
            height.wrapping_neg(),
            1 | (32 << 16),
            0,
            len,
            0,
            0,
            0,
            0,
        ] {
            dib.extend_from_slice(&value.to_le_bytes());
        }
        dib.resize(len as usize + 40, 0);
        pixels.CopyPixels(std::ptr::null(), width * 4, &mut dib[40..])?;
        Ok(dib)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wic_dib_png_reencode() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let first = dib_from_image(include_bytes!("../../src/app.png")).unwrap();
            let width = i32::from_le_bytes(first[4..8].try_into().unwrap());
            let height = -i32::from_le_bytes(first[8..12].try_into().unwrap());
            assert!(width > 0 && height > 0);
            let bitmap = CreateBitmap(width, height, 1, 32, Some(first[40..].as_ptr().cast()));
            assert!(!bitmap.is_invalid());
            let bytes = png_from_bitmap(bitmap).unwrap();
            let _ = DeleteObject(bitmap.into());
            assert!(bytes.starts_with(b"\x89PNG"));
            assert_eq!(dib_from_image(&bytes).unwrap().len(), first.len());
            assert!(dib_from_image(&[1, 2, 3]).is_err());
            CoUninitialize();
        }
    }
}

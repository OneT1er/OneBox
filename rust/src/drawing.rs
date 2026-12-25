//! Direct2D + DirectWrite on a premultiplied BGRA surface. The surface
//! survives refreshes and is replaced only when the physical size changes.
use std::collections::HashMap;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
    },
    core::{Error, Result, w},
};
use windows_numerics::Vector2;

pub type Rect = D2D_RECT_F;
pub fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}
fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (rgb >> 16 & 255) as f32 / 255.,
        g: (rgb >> 8 & 255) as f32 / 255.,
        b: (rgb & 255) as f32 / 255.,
        a: 1.,
    }
}

pub(crate) struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    size: SIZE,
}
impl Surface {
    pub fn copy(source: HDC, area: RECT) -> Result<Self> {
        let size = SIZE {
            cx: area.right.saturating_sub(area.left),
            cy: area.bottom.saturating_sub(area.top),
        };
        if size.cx <= 0 || size.cy <= 0 || size.cx as i64 * size.cy as i64 > 64 * 1024 * 1024 {
            return Err(Error::from(E_INVALIDARG));
        }
        let dest = Self::new(size)?;
        unsafe {
            BitBlt(
                dest.dc,
                0,
                0,
                size.cx,
                size.cy,
                Some(source),
                area.left,
                area.top,
                SRCCOPY,
            )?;
            GdiFlush().ok()?;
        }
        Ok(dest)
    }
    pub fn pixels(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, (self.size.cx * self.size.cy * 4) as usize) }
    }
    pub fn png(self) -> Result<Vec<u8>> {
        unsafe {
            SelectObject(self.dc, self.old);
        }
        crate::images::png_from_bitmap(self.bitmap)
    }
    fn new(size: SIZE) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        unsafe {
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                let _ = DeleteObject(bitmap.into());
                return Err(Error::from_thread());
            }
            let old = SelectObject(dc, bitmap.into());
            if old.is_invalid() {
                let _ = DeleteDC(dc);
                let _ = DeleteObject(bitmap.into());
                return Err(Error::from_thread());
            }
            Ok(Self {
                dc,
                bitmap,
                old,
                bits: bits.cast(),
                size,
            })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    Hint,
    Key,
    Paragraph,
    Label,
    Heading,
    Number,
    Small,
    Brand,
    Icon,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Canvas {
    symbols: crate::symbols::Symbols,
    icons: HashMap<String, Option<ID2D1Bitmap>>,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    writer: IDWriteFactory,
    fonts: HashMap<(Font, Align), IDWriteTextFormat>,
    surface: Surface,
}
impl Canvas {
    pub fn new(size: SIZE) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            })?;
            let brush = target.CreateSolidColorBrush(&color(0), None)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let writer: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = HashMap::new();
            let preferred = windows::core::HSTRING::from(
                crate::prefs::get("App.FontFamily")
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| "Microsoft YaHei UI".into()),
            );
            for (font, em, bold) in [
                (Font::Paragraph, 13., false),
                (Font::Hint, 11., false),
                (Font::Key, 11., false),
                (Font::Label, 12., false),
                (Font::Heading, 12., true),
                (Font::Number, 17., true),
                (Font::Small, 11., false),
                (Font::Brand, 13., true),
                (Font::Icon, 14., false),
            ] {
                for (align, style) in [
                    (Align::Left, DWRITE_TEXT_ALIGNMENT_LEADING),
                    (Align::Right, DWRITE_TEXT_ALIGNMENT_TRAILING),
                    (Align::Center, DWRITE_TEXT_ALIGNMENT_CENTER),
                ] {
                    let family = if font == Font::Key {
                        w!("Consolas")
                    } else if font == Font::Icon {
                        w!("Segoe MDL2 Assets")
                    } else {
                        windows::core::PCWSTR(preferred.as_ptr())
                    };
                    let weight = if bold {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    };
                    let fmt = writer.CreateTextFormat(
                        family,
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        em,
                        w!("zh-CN"),
                    )?;
                    fmt.SetTextAlignment(style)?;
                    if matches!(font, Font::Paragraph | Font::Hint) {
                        fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                    } else {
                        fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    }
                    if font != Font::Icon {
                        let ellipsis = writer.CreateEllipsisTrimmingSign(&fmt)?;
                        fmt.SetTrimming(
                            &DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                ..Default::default()
                            },
                            &ellipsis,
                        )?;
                    }
                    fonts.insert((font, align), fmt);
                }
            }
            Ok(Self {
                symbols: crate::symbols::Symbols::new(&factory)?,
                target,
                brush,
                writer,
                fonts,
                icons: HashMap::new(),
                surface: Surface::new(size)?,
            })
        }
    }
    pub fn symbol(&self, name: &str, bounds: Rect, tint: u32) {
        unsafe {
            self.brush.SetColor(&color(tint));
        }
        self.symbols.draw(&self.target, &self.brush, name, bounds);
    }
    pub fn sync_icons(&mut self, launcher: &crate::launcher::Launcher) {
        let paths = &launcher.paths;
        self.icons.retain(|key, _| paths.contains(key));
        for path in paths {
            if !self.icons.contains_key(path) {
                if path.contains("://") || crate::favicon::shortcut(path) {
                    if let Some(bytes) = launcher.web.get(path) {
                        let bitmap = crate::images::site_icon(bytes).and_then(|image| unsafe {
                            self.target.CreateBitmapFromWicBitmap(&image, None)
                        });
                        self.icons.insert(path.clone(), bitmap.ok());
                    }
                    continue;
                }
                self.icons.insert(
                    path.clone(),
                    crate::launcher::load_icon(&self.target, path).ok(),
                );
            }
        }
    }
    pub fn bitmap(&self, bytes: &[u8], max: u32) -> Result<ID2D1Bitmap> {
        let pixels = crate::images::thumbnail(bytes, max)?;
        unsafe { self.target.CreateBitmapFromWicBitmap(&pixels, None) }
    }
    pub fn picture(&self, image: &ID2D1Bitmap, area: Rect, zoom: f32, offset: (f32, f32)) {
        unsafe {
            let size = image.GetPixelSize();
            let (w, h) = (area.right - area.left, area.bottom - area.top);
            let ratio = (w / size.width as f32).min(h / size.height as f32) * zoom;
            let (sw, sh) = (size.width as f32 * ratio, size.height as f32 * ratio);
            let bounds = rect(
                area.left + (w - sw) * 0.5 + offset.0,
                area.top + (h - sh) * 0.5 + offset.1,
                sw,
                sh,
            );
            self.target
                .PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
            self.target.DrawBitmap(
                image,
                Some(&bounds),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            self.target.PopAxisAlignedClip();
        }
    }
    pub fn icon(&self, path: &str, bounds: Rect) -> bool {
        if let Some(Some(bitmap)) = self.icons.get(path) {
            unsafe {
                self.target.DrawBitmap(
                    bitmap,
                    Some(&bounds),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            true
        } else {
            false
        }
    }
    pub fn begin(&mut self, size: SIZE, scale: f32) -> Result<()> {
        if self.surface.size != size {
            self.surface = Surface::new(size)?;
        }
        unsafe {
            self.target.BindDC(
                self.surface.dc,
                &RECT {
                    right: size.cx,
                    bottom: size.cy,
                    ..Default::default()
                },
            )?;
            self.target.SetDpi(96. * scale, 96. * scale);
            self.target.BeginDraw();
            self.target.Clear(None);
        }
        Ok(())
    }
    pub fn dc(&self) -> HDC {
        self.surface.dc
    }
    pub fn blit(&self, dc: HDC) -> Result<()> {
        self.blit_at(dc, 0, 0)
    }
    pub fn blit_at(&self, dc: HDC, left: i32, top: i32) -> Result<()> {
        unsafe {
            self.target.EndDraw(None, None)?;
            BitBlt(
                dc,
                left,
                top,
                self.surface.size.cx,
                self.surface.size.cy,
                Some(self.surface.dc),
                0,
                0,
                SRCCOPY,
            )
        }
    }
    pub fn present(&self, hwnd: HWND, point: POINT) -> Result<()> {
        let blend = BLENDFUNCTION {
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        unsafe {
            self.target.EndDraw(None, None)?;
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&point),
                Some(&self.surface.size),
                Some(self.surface.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
    pub fn clip(&self, area: Rect, draw: impl FnOnce()) {
        unsafe {
            self.target
                .PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
            draw();
            self.target.PopAxisAlignedClip();
        }
    }
    pub fn dim(&self, bounds: Rect, rgb: u32) {
        unsafe {
            self.brush.SetOpacity(0.48);
            self.fill(bounds, 6., rgb);
            self.brush.SetOpacity(1.);
        }
    }
    pub fn fill(&self, bounds: Rect, radius: f32, rgb: u32) {
        // A large radius means "capsule"; keep both axes circular.
        let side = (bounds.right - bounds.left).min(bounds.bottom - bounds.top);
        let radius = radius.min(side * 0.5).max(0.);
        unsafe {
            self.brush.SetColor(&color(rgb));
            self.target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: bounds,
                    radiusX: radius,
                    radiusY: radius,
                },
                &self.brush,
            );
        }
    }
    pub fn line(&self, from: (f32, f32), to: (f32, f32), width: f32, rgb: u32) {
        unsafe {
            self.brush.SetColor(&color(rgb));
            self.target.DrawLine(
                Vector2 {
                    X: from.0,
                    Y: from.1,
                },
                Vector2 { X: to.0, Y: to.1 },
                &self.brush,
                width,
                None,
            );
        }
    }
    // Batch a trace into one geometry. Thousands of separate DrawLine calls
    // during a pan cause large transient allocations on the software target.
    // A false flag starts a new figure, preserving breaks and isolated readings.
    pub fn polyline(
        &self,
        points: impl Iterator<Item = (f32, f32, bool)>,
        width: f32,
        rgb: u32,
    ) -> Result<()> {
        unsafe {
            let path = self.target.GetFactory()?.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.SetSegmentFlags(D2D1_PATH_SEGMENT_FORCE_ROUND_LINE_JOIN);
            let mut open = false;
            for (x, y, connected) in points {
                let p = Vector2 { X: x, Y: y };
                if open && connected {
                    sink.AddLine(p);
                } else {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(p, D2D1_FIGURE_BEGIN_HOLLOW);
                    open = true;
                    self.fill(rect(x - 1.8, y - 1.8, 3.6, 3.6), 1.8, rgb);
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            self.brush.SetColor(&color(rgb));
            self.target.DrawGeometry(&path, &self.brush, width, None);
        }
        Ok(())
    }
    pub fn measure(&self, text: &str, style: Font, width: f32) -> (f32, f32) {
        unsafe {
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if let Ok(layout) = self.writer.CreateTextLayout(
                &text.encode_utf16().collect::<Vec<_>>(),
                &self.fonts[&(style, Align::Left)],
                width,
                8192.,
            ) {
                let _ = layout.GetMetrics(&mut metrics);
            }
            (metrics.width.ceil(), metrics.height.ceil())
        }
    }
    pub fn sample(&self, text: &str, area: Rect, family: &str, rgb: u32) {
        unsafe {
            let Ok(fmt) = self.writer.CreateTextFormat(
                &windows::core::HSTRING::from(family),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.,
                w!("zh-CN"),
            ) else {
                return;
            };
            self.brush.SetColor(&color(rgb));
            self.target.DrawText(
                &text.encode_utf16().collect::<Vec<_>>(),
                &fmt,
                &area,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    pub fn text(&self, text: &str, bounds: Rect, style: Font, align: Align, rgb: u32) {
        unsafe {
            self.brush.SetColor(&color(rgb));
            let units: Vec<u16> = text.encode_utf16().collect();
            self.target.DrawText(
                &units,
                &self.fonts[&(style, align)],
                &bounds,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    // Explicit smoke mode only. Capture this surface, never the desktop.
    pub fn print_window(hwnd: HWND, path: &std::path::Path) -> Result<()> {
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r)?;
            let canvas = Self::new(SIZE {
                cx: r.right,
                cy: r.bottom,
            })?;
            SendMessageW(
                hwnd,
                WM_PRINT,
                Some(WPARAM(canvas.surface.dc.0 as usize)),
                Some(LPARAM((PRF_CLIENT | PRF_CHILDREN) as isize)),
            );
            GdiFlush().ok()?;
            canvas.save_bmp(path)?;
        }
        Ok(())
    }
    pub fn finish_bmp(&self, path: &std::path::Path) -> Result<()> {
        unsafe {
            self.target.EndDraw(None, None)?;
        }
        self.save_bmp(path)?;
        Ok(())
    }
    pub fn save_bmp(&self, path: &std::path::Path) -> std::io::Result<()> {
        use std::io::Write;
        let size = self.surface.size;
        let bytes = (size.cx * size.cy * 4) as u32;
        let mut f = std::fs::File::create(path)?;
        f.write_all(b"BM")?;
        for field in [
            54 + bytes,
            0,
            54,
            40,
            size.cx as u32,
            (-size.cy) as u32,
            1 | (32 << 16),
            0,
            bytes,
            0,
            0,
            0,
            0,
        ] {
            f.write_all(&field.to_le_bytes())?;
        }
        // Surface owns the 32bpp DIB for the duration of this read.
        f.write_all(self.surface.pixels())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grab_subrectangle_from_offscreen_dc() {
        let source = Surface::new(SIZE { cx: 32, cy: 28 }).unwrap();
        unsafe {
            PatBlt(source.dc, 0, 0, 32, 28, BLACKNESS).ok().unwrap();
            PatBlt(source.dc, 8, 4, 12, 10, WHITENESS).ok().unwrap();
        }
        let region = Surface::copy(
            source.dc,
            RECT {
                left: 8,
                top: 4,
                right: 20,
                bottom: 14,
            },
        )
        .unwrap();
        assert_eq!(region.pixels().len(), 480);
        assert!(
            region
                .pixels()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3] == [255, 255, 255])
        );
    }
}

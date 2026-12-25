use crate::theme::t;
use crate::{
    desktop,
    drawing::{Align::*, Canvas, Font::*, rect},
    prefs,
    screenshot::Report,
    windows_ui,
};
use std::{
    fs,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Direct2D::ID2D1Bitmap,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::Result,
};
fn origin(area: RECT, size: SIZE, corner: u8) -> POINT {
    let left = matches!(corner, 1 | 3);
    let top = matches!(corner, 2 | 3);
    POINT {
        x: (if left {
            area.left + 12
        } else {
            area.right - size.cx - 12
        })
        .clamp(area.left, (area.right - size.cx).max(area.left)),
        y: (if top {
            area.top + 8
        } else {
            area.bottom - size.cy - 8
        })
        .clamp(area.top, (area.bottom - size.cy).max(area.top)),
    }
}
struct Card {
    compact: bool,
    report: Report,
    image: Option<ID2D1Bitmap>,
    w: f32,
    h: f32,
}
impl Card {
    fn draw(&self, c: &Canvas, remaining: f32) {
        let (w, h) = (self.w, self.h);
        c.fill(rect(0., 0., w, h), 11., t().selected);
        c.fill(rect(1., 1., w - 2., h - 2.), 10., t().card);
        let top = if self.compact || self.report.is_err() {
            8.
        } else {
            185.
        };
        c.symbol("Close", rect(w - 28., top + 12., 12., 12.), t().soft);
        match &self.report {
            Err(e) => {
                c.symbol("Error", rect(13., 18., 18., 18.), t().danger);
                c.text(
                    "截图失败",
                    rect(42., 9., w - 82., 20.),
                    Heading,
                    Left,
                    t().text,
                );
                let chars: Vec<_> = e.chars().take(60).collect();
                for (i, row) in chars.chunks(20).enumerate() {
                    c.text(
                        &row.iter().collect::<String>(),
                        rect(42., 31. + i as f32 * 16., w - 65., 16.),
                        Small,
                        Left,
                        t().soft,
                    );
                }
            }
            Ok(file) => {
                let r = if self.compact {
                    rect(8., 8., 64., 36.)
                } else {
                    rect(8., 8., w - 16., 168.)
                };
                c.fill(r, 7., t().bg);
                if let Some(img) = &self.image {
                    c.picture(img, r, 1., (0., 0.));
                }
                let x = if self.compact { 82. } else { 40. };
                c.text(
                    "截图已保存",
                    rect(x, top, w - x - 40., 19.),
                    Heading,
                    Left,
                    t().text,
                );
                if self.compact {
                    c.text(
                        "点击打开文件夹",
                        rect(x, top + 19., w - x - 40., 17.),
                        Small,
                        Left,
                        t().soft,
                    );
                } else {
                    c.symbol("Success", rect(14., top + 8., 18., 18.), t().success);
                    let name = file.path.file_name().unwrap_or_default().to_string_lossy();
                    c.text(
                        &format!("{} · {} · {name}", file.app, file.source),
                        rect(x, top + 19., w - x - 134., 17.),
                        Small,
                        Left,
                        t().soft,
                    );
                    c.fill(rect(w - 122., top + 3., 84., 30.), 6., t().selected);
                    c.text(
                        "打开文件夹",
                        rect(w - 122., top + 3., 84., 30.),
                        Label,
                        Center,
                        t().text,
                    );
                }
            }
        }
        c.fill(
            rect(14., h - 7., (w - 28.) * remaining, 2.),
            1.,
            t().primary,
        );
    }
}
pub fn preview(dir: &std::path::Path) -> Result<()> {
    let size = SIZE { cx: 320, cy: 238 };
    let mut c = Canvas::new(size)?;
    let path = dir.join("chart.bmp");
    let image = Some(c.bitmap(&fs::read(&path)?, 544)?);
    let report = Ok(crate::screenshot::Saved {
        app: "OneBox".into(),
        path,
        source: "测试预览",
    });
    let card = Card {
        compact: false,
        report,
        image,
        w: 320.,
        h: 238.,
    };
    c.begin(size, 1.)?;
    card.draw(&c, 0.65);
    c.finish_bmp(&dir.join("toast.bmp"))
}
pub fn show(owner: HWND, report: Report) -> Result<HWND> {
    show_options(
        owner,
        report,
        prefs::enabled("Screenshot.ToastCompact", false),
        prefs::number("Screenshot.ToastDurationSeconds").unwrap_or(5),
        prefs::number("Screenshot.ToastPosition").unwrap_or(0),
    )
}
pub fn example(owner: HWND, compact: bool, seconds: u64, corner: u8) -> Result<HWND> {
    let sample = crate::screenshot::Saved {
        app: "OneBox".into(),
        path: "OneBox.png".into(),
        source: "预览",
    };
    show_options(owner, Ok(sample), compact, seconds, corner)
}
fn show_options(
    owner: HWND,
    report: Report,
    compact: bool,
    seconds: u64,
    corner: u8,
) -> Result<HWND> {
    let duration = Duration::from_secs(seconds.clamp(1, 30));
    let (w, h) = (
        if compact { 260. } else { 320. },
        if report.is_err() {
            92.
        } else if compact {
            60.
        } else {
            238.
        },
    );
    let scale = unsafe { GetDpiForWindow(owner) }.max(96) as f32 / 96.;
    let size = SIZE {
        cx: (w * scale) as i32,
        cy: (h * scale) as i32,
    };
    let pos = origin(
        desktop::monitor(unsafe { GetForegroundWindow() }).rcWork,
        size,
        corner,
    );
    let mut canvas = Canvas::new(size)?;
    let image = report.as_ref().ok().and_then(|saved| {
        if saved.source == "预览" {
            return canvas.bitmap(include_bytes!("../../src/app.png"), 544).ok();
        }
        if saved.path.metadata().ok()?.len() > 256 * 1024 * 1024 {
            return None;
        }
        let bytes = fs::read(&saved.path).ok()?;
        canvas.bitmap(&bytes, if compact { 128 } else { 544 }).ok()
    });
    let card = Card {
        report,
        compact,
        image,
        w,
        h,
    };
    let mut last = Instant::now();
    let mut remaining = duration;
    let hwnd = windows_ui::create(
        "OneBox · 截图通知",
        WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        move |hwnd, msg, _, lp| {
            match msg {
                WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
                WM_LBUTTONUP => {
                    let p = windows_ui::coordinates(lp);
                    if let Ok(saved) = &card.report
                        && saved.source != "预览"
                        && (p.x as f32) < (w - 36.) * scale
                        && let Some(dir) = saved.path.parent()
                    {
                        let _ = desktop::open(&dir.to_string_lossy());
                    }
                    windows_ui::close(hwnd);
                }
                WM_RBUTTONUP => windows_ui::close(hwnd),
                WM_TIMER | WM_APP => {
                    let mut p = POINT::default();
                    let hover = unsafe { GetCursorPos(&mut p).is_ok() }
                        && p.x >= pos.x
                        && p.y >= pos.y
                        && p.x < pos.x + size.cx
                        && p.y < pos.y + size.cy;
                    let now = Instant::now();
                    let dt = now.duration_since(last);
                    last = now;
                    if hover && msg == WM_TIMER {
                        return Some(LRESULT(0));
                    }
                    remaining = remaining.saturating_sub(dt);
                    if remaining.is_zero() || canvas.begin(size, scale).is_err() {
                        windows_ui::close(hwnd);
                        return Some(LRESULT(0));
                    }
                    card.draw(&canvas, remaining.as_secs_f32() / duration.as_secs_f32());
                    if canvas.present(hwnd, pos).is_err() {
                        windows_ui::close(hwnd);
                    }
                }
                _ => return None,
            }
            Some(LRESULT(0))
        },
    )?;
    unsafe {
        if prefs::enabled("Screenshot.ToastExcludeFromCapture", true) {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        SendMessageW(hwnd, WM_APP, None, None);
        SetTimer(Some(hwnd), 1, 100, None);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    Ok(hwnd)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clamp_to_work_area() {
        let a = RECT {
            left: -1920,
            top: -40,
            right: 0,
            bottom: 1000,
        };
        let size = SIZE { cx: 300, cy: 220 };
        assert_eq!(origin(a, size, 0), POINT { x: -312, y: 772 });
        assert_eq!(origin(a, size, 3), POINT { x: -1908, y: -32 });
        assert_eq!(
            origin(a, SIZE { cx: 4000, cy: 3000 }, 2),
            POINT { x: -1920, y: -40 }
        );
    }
}

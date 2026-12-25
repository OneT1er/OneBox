use crate::theme::t;
use crate::{
    clipboard,
    drawing::{Align::*, Canvas, Font::*, Rect, rect},
    ui,
    windows_ui::{self, Content, Frame},
};
use windows::{
    Win32::{Foundation::HWND, Graphics::Direct2D::ID2D1Bitmap},
    core::Result,
};

const LEFT: f32 = 526.;
const ROW: f32 = 82.;
/// Translated paragraphs visible at once.
const SHOWN: usize = 5;
// Buttons shared by painting and hit testing.
fn close_box() -> Rect {
    rect(752., 506., 72., 32.)
}
fn select_box() -> Rect {
    rect(644., 506., 100., 32.)
}
fn image_box() -> Rect {
    rect(LEFT, 506., 100., 32.)
}
fn copy_box() -> Rect {
    rect(704., 44., 120., 32.)
}
fn all_box() -> Rect {
    rect(LEFT, 44., 84., 32.)
}
fn row_box(i: usize) -> Rect {
    rect(LEFT, 84. + i as f32 * ROW, 298., ROW - 8.)
}
struct Translation {
    raw: Option<Vec<u8>>,
    bitmap: Option<ID2D1Bitmap>,
    tried: bool,
    zoom: f32,
    pan: (f32, f32),
    text: String,
    lines: Vec<String>,
    top: usize,
    select: bool,
    checked: Vec<bool>,
    status: String,
}
impl Translation {
    fn new(text: String, raw: Option<Vec<u8>>) -> Self {
        let lines: Vec<_> = text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let checked = vec![false; lines.len()];
        let status = format!(
            "识别 {} 段 · 百度翻译 · Ctrl+滚轮缩放 · Esc 关闭",
            lines.len()
        );
        Self {
            raw,
            bitmap: None,
            tried: false,
            zoom: 1.,
            pan: (0., 0.),
            text,
            lines,
            top: 0,
            select: false,
            checked,
            status,
        }
    }
    fn selected(&self) -> String {
        self.lines
            .iter()
            .zip(&self.checked)
            .filter(|(_, checked)| **checked)
            .map(|(line, _)| line.as_str())
            .collect::<Vec<_>>()
            .join("\r\n")
    }
}
impl Content for Translation {
    fn scroll(&mut self, f: Frame, dir: f32, ctrl: bool, shift: bool) {
        if f.x >= LEFT {
            self.top = self
                .top
                .saturating_add_signed(-dir.signum() as isize)
                .min(self.lines.len().saturating_sub(SHOWN));
        } else {
            if ctrl {
                self.zoom = (self.zoom * 1.1f32.powf(dir)).clamp(1., 8.);
            } else if shift {
                self.pan.0 += dir * 48.
            } else {
                self.pan.1 += dir * 48.
            }
            let (dx, dy) = ((self.zoom - 1.) * 242., (self.zoom - 1.) * 210.);
            self.pan.0 = self.pan.0.clamp(-dx, dx);
            self.pan.1 = self.pan.1.clamp(-dy, dy);
        }
    }
    fn click(&mut self, f: Frame) -> Result<()> {
        if f.on(close_box()) {
            windows_ui::close(f.hwnd);
            return Ok(());
        }
        if f.on(select_box()) {
            self.select = !self.select;
            if !self.select {
                self.checked.fill(false);
            }
        } else if self.select && f.on(all_box()) {
            let all = self.checked.iter().all(|b| *b);
            self.checked.fill(!all);
        } else if f.on(copy_box()) {
            let picked = if self.select {
                self.selected()
            } else {
                self.text.clone()
            };
            if !picked.is_empty() {
                clipboard::write_text(f.hwnd, &picked)?;
                self.status = if self.select {
                    "已复制所选译文"
                } else {
                    "已复制全部译文"
                }
                .into();
            }
        } else if let Some(i) = (0..SHOWN).find(|i| f.on(row_box(*i))) {
            let line = self.top + i;
            if let Some(text) = self.lines.get(line) {
                if self.select {
                    self.checked[line] = !self.checked[line];
                } else {
                    clipboard::write_text(f.hwnd, text)?;
                    self.status = format!("已复制第 {} 段译文", line + 1);
                }
            }
        } else if f.on(image_box())
            && let Some(png) = &self.raw
        {
            clipboard::write_png(f.hwnd, png)?;
            self.status = "已复制翻译图片".into();
        }
        Ok(())
    }
    fn draw(&mut self, c: &Canvas, f: Frame) {
        f.header(c, "Translate", "图片翻译");
        self.draw_picture(c);
        self.draw_toolbar(c, f);
        self.draw_lines(c, f);
        c.text(
            &self.status,
            rect(16., 506., 496., 32.),
            Hint,
            Left,
            t().soft,
        );
        if self.bitmap.is_some() {
            f.button(c, image_box(), "复制图片", false);
        }
        let label = if self.select {
            "取消选择"
        } else {
            "选择复制"
        };
        f.button(c, select_box(), label, false);
        f.button(c, close_box(), "关闭", false);
    }
}
impl Translation {
    fn draw_picture(&mut self, c: &Canvas) {
        let r = rect(16., 44., 496., 450.);
        ui::outlined(c, r, t().card_radius, t().well, t().border);
        if !self.tried {
            self.tried = true;
            self.bitmap = self
                .raw
                .as_ref()
                .and_then(|bytes| c.bitmap(bytes, 4096).ok());
        }
        let area = ui::inset(r, 8.);
        if let Some(image) = &self.bitmap {
            c.picture(image, area, self.zoom, self.pan);
        } else {
            c.text("没有可显示的贴合图", area, Label, Center, t().soft);
        }
    }
    fn draw_toolbar(&self, c: &Canvas, f: Frame) {
        let count = self.checked.iter().filter(|v| **v).count();
        let copy = if self.select {
            let all = !self.checked.is_empty() && count == self.checked.len();
            let label = if all { "全不选" } else { "全选" };
            f.button(c, all_box(), label, false);
            format!("复制 {count} 段")
        } else {
            let title = format!("译文 · {} 段", self.lines.len());
            let r = rect(LEFT, 44., 170., 32.);
            c.text(&title, r, Heading, Left, t().text);
            "复制全部译文".into()
        };
        f.button(c, copy_box(), &copy, true);
    }
    fn draw_lines(&self, c: &Canvas, f: Frame) {
        if self.lines.is_empty() {
            let r = rect(LEFT, 84., 298., SHOWN as f32 * ROW - 8.);
            c.text("图片里没有识别到文字", r, Label, Center, t().soft);
        }
        for (index, line) in self.lines.iter().enumerate().skip(self.top).take(SHOWN) {
            let r = row_box(index - self.top);
            let picked = self.checked[index];
            let edge = if picked {
                t().primary
            } else if t().dark {
                t().card
            } else {
                t().border
            };
            let ground = if f.on(r) { t().hover } else { t().card };
            ui::outlined(c, r, t().control_radius + 2., ground, edge);
            let (x, y) = (r.left + 10., r.top);
            if self.select {
                ui::checkbox(c, x + 1., y + 19., picked);
            } else {
                let badge = rect(x, y + 9., 20., 20.);
                c.fill(badge, 10., t().active);
                let number = (index + 1).to_string();
                c.text(&number, badge, Small, Center, t().accent_text);
                if f.on(r) {
                    let r = rect(r.right - 24., y + 12., 13., 13.);
                    c.symbol("Clipboard", r, t().soft);
                }
            }
            let text = rect(x + 28., y + 7., 230., 60.);
            c.text(line, text, Paragraph, Left, t().text);
        }
        ui::scrollbar(
            c,
            rect(828., 84., 4., SHOWN as f32 * ROW - 8.),
            self.top as f32 * ROW,
            self.lines.len() as f32 * ROW - 8.,
        );
    }
}
pub fn preview(dir: &std::path::Path) -> Result<()> {
    let bmp = std::fs::read(dir.join("sections.bmp"))?;
    let mut result = Translation::new(
        "硬件监控\n电源计划\n音频输出\n立即清理\n剪贴板".into(),
        Some(bmp),
    );
    result.select = true;
    result.checked[1] = true;
    windows_ui::preview(&dir.join("image-translation.bmp"), 840, 552, result)
}
pub fn show(owner: HWND, text: String, image: Option<Vec<u8>>) -> Result<()> {
    windows_ui::open(owner, "图片翻译", 840., 552., Translation::new(text, image))?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picking_segments_preserves_reading_order() {
        let mut dialog = Translation::new(" 甲 \r\n乙\n\n 丙".into(), None);
        dialog.checked[2] = true;
        dialog.checked[0] = true;
        assert_eq!(dialog.selected(), "甲\r\n丙");
        dialog.scroll(Frame::default(), 500., true, false);
        assert_eq!(dialog.zoom, 8.);
        dialog.scroll(Frame::default(), -500., true, false);
        assert_eq!(dialog.zoom, 1.);
    }
}

use crate::theme::t;
use crate::{
    clipboard,
    drawing::{Align::*, Canvas, Font::*, rect},
    windows_ui::{self, Content, Frame},
};
use windows::{
    Win32::{Foundation::HWND, Graphics::Direct2D::ID2D1Bitmap},
    core::Result,
};

const LEFT: f32 = 526.;
const ROW: f32 = 82.;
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
        let status = format!("识别 {} 段 · 百度翻译 · Ctrl+滚轮缩放图片", lines.len());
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
                .min(self.lines.len().saturating_sub(5));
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
        if f.over(754., 508., 72., 32.) {
            windows_ui::close(f.hwnd);
            return Ok(());
        }
        if f.over(647., 508., 99., 32.) {
            self.select = !self.select;
            if !self.select {
                self.checked.fill(false);
            }
        } else if self.select && f.over(LEFT, 40., 100., 32.) {
            let all = self.checked.iter().all(|b| *b);
            self.checked.fill(!all);
        } else if f.over(706., 40., 120., 32.) {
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
        } else if f.over(LEFT, 80., 300., ROW * 5.) {
            let line = self.top + ((f.y - 80.) / ROW) as usize;
            if let Some(text) = self.lines.get(line) {
                if self.select {
                    self.checked[line] = !self.checked[line];
                } else {
                    clipboard::write_text(f.hwnd, text)?;
                    self.status = format!("已复制第 {} 段译文", line + 1);
                }
            }
        } else if f.over(537., 508., 100., 32.)
            && let Some(png) = &self.raw
        {
            clipboard::write_png(f.hwnd, png)?;
            self.status = "已复制翻译图片".into();
        }
        Ok(())
    }
    fn draw(&mut self, c: &Canvas, f: Frame) {
        f.header(c, "Translate", "图片翻译");
        c.fill(rect(12., 40., 502., 450.), 10., t().well);
        if !self.tried {
            self.tried = true;
            self.bitmap = self
                .raw
                .as_ref()
                .and_then(|bytes| c.bitmap(bytes, 4096).ok());
        }
        if let Some(image) = &self.bitmap {
            c.picture(image, rect(20., 48., 486., 434.), self.zoom, self.pan);
            f.button(c, rect(537., 508., 100., 32.), "复制图片", false);
        } else {
            c.text(
                "没有可显示的贴合图",
                rect(20., 48., 486., 434.),
                Label,
                Center,
                t().soft,
            );
        }
        let top_label = if self.select {
            "全选".to_owned()
        } else {
            format!("译文 · {} 段", self.lines.len())
        };
        c.text(
            &top_label,
            rect(LEFT, 40., 170., 32.),
            Heading,
            Left,
            t().text,
        );
        let copy = if self.select {
            format!("复制 {} 段", self.checked.iter().filter(|v| **v).count())
        } else {
            "复制全部译文".into()
        };
        f.button(c, rect(706., 40., 120., 32.), &copy, true);
        for (index, line) in self.lines.iter().enumerate().skip(self.top).take(5) {
            let y = 80. + (index - self.top) as f32 * ROW;
            let active = self.checked[index];
            c.fill(
                rect(LEFT, y, 300., ROW - 6.),
                8.,
                if active {
                    t().active
                } else if f.over(LEFT, y, 300., ROW - 6.) {
                    t().hover
                } else {
                    t().card
                },
            );
            c.fill(rect(LEFT + 9., y + 9., 19., 19.), 9.5, t().selected);
            c.text(
                &(index + 1).to_string(),
                rect(LEFT + 9., y + 9., 19., 19.),
                Small,
                Center,
                t().text,
            );
            c.text(
                line,
                rect(LEFT + 36., y + 8., 231., 60.),
                Paragraph,
                Left,
                t().text,
            );
            c.symbol(
                if active {
                    "Success"
                } else if self.select {
                    "DefaultMetric"
                } else {
                    "Clipboard"
                },
                rect(LEFT + 276., y + 12., 13., 13.),
                t().soft,
            );
        }
        if self.lines.len() > 5 {
            let step = 410. / self.lines.len() as f32;
            c.fill(
                rect(828., 80. + step * self.top as f32, 3., 5. * step),
                1.5,
                t().disabled,
            );
        }
        c.text(
            &self.status,
            rect(12., 508., 510., 32.),
            Small,
            Left,
            t().soft,
        );
        f.button(
            c,
            rect(647., 508., 99., 32.),
            if self.select {
                "取消选择"
            } else {
                "选择复制"
            },
            false,
        );
        f.button(c, rect(754., 508., 72., 32.), "关闭", false);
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

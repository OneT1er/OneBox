//! Draws any page of `content.rs` and records what can be clicked.
use super::{
    schema::{Kind, PAGES, Row, Section},
    *,
};
use crate::ui;

const PAD: f32 = 16.;
const RIGHT: f32 = LEFT + WIDTH - PAD;

/// Where the zoom slider sits. Only `x` matters to `set_pct`.
pub(super) fn scale_track(mid: f32) -> Rect {
    rect(RIGHT - 254., mid - 13., 120., 26.)
}
pub(super) fn nav(i: usize) -> Rect {
    let groups = (1..=i)
        .filter(|&n| PAGES[n].group != PAGES[n - 1].group)
        .count();
    rect(
        10.,
        76. + i as f32 * 34. + groups as f32 * 32.,
        SIDE - 20.,
        32.,
    )
}
fn control_width(kind: Kind) -> f32 {
    match kind {
        Kind::Toggle => ui::SWITCH.0,
        Kind::Integer(..) => 118.,
        Kind::Scale => 254.,
        Kind::Font => 210.,
        Kind::Text | Kind::Paragraph | Kind::Secret => 300.,
        Kind::Path => 330.,
        Kind::Shortcut => 230.,
        Kind::ReadOnly => 120.,
        Kind::Corner => 264.,
        Kind::Module(..) => 112.,
        Kind::Theme => 0.,
        _ => 104.,
    }
}

struct Painter<'a> {
    ui: &'a Settings,
    canvas: &'a Canvas,
    frame: Frame,
    hits: &'a mut Vec<(Rect, Op)>,
    y: f32,
}
impl<'a> Painter<'a> {
    fn section(&mut self, section: &'a Section, first: usize) {
        let c = self.canvas;
        if !section.caption.is_empty() {
            let r = rect(LEFT + 4., self.y, WIDTH - 8., 20.);
            c.text(section.caption, r, Heading, Left, t().soft);
            self.y += 26.;
        }
        let rows: Vec<_> = section
            .rows
            .iter()
            .map(|row| {
                let detail = self.ui.detail(row);
                let h = self.height(row, &detail);
                (row, detail, h)
            })
            .collect();
        let total = rows.iter().map(|r| r.2).sum();
        ui::card(c, rect(LEFT, self.y, WIDTH, total));
        for (n, (row, detail, h)) in rows.iter().enumerate() {
            if n > 0 {
                let x = if row.icon.is_empty() { PAD } else { 48. };
                ui::divider(c, LEFT + x, self.y, WIDTH - x);
            }
            let start = self.hits.len();
            self.row(first + n, row, detail, *h);
            if !row.parent.is_empty() && self.ui.read(row.parent) != "1" {
                self.hits.truncate(start);
                let r = rect(LEFT + 2., self.y + 2., WIDTH - 4., h - 4.);
                c.dim(r, t().card);
            }
            self.y += h;
        }
        if !section.footnote.is_empty() {
            let h = c.measure(section.footnote, Hint, WIDTH - 8.).1;
            let r = rect(LEFT + 4., self.y + 6., WIDTH - 8., h + 2.);
            c.text(section.footnote, r, Hint, Left, t().soft);
            self.y += h + 8.;
        }
        self.y += 18.;
    }
    fn label_width(&self, row: &Row) -> f32 {
        let icon = if row.icon.is_empty() { 0. } else { 32. };
        WIDTH - PAD * 2. - icon - control_width(row.kind) - 12.
    }
    fn height(&self, row: &Row, detail: &str) -> f32 {
        let least = match row.kind {
            Kind::Theme => return 146.,
            Kind::Paragraph => 88.,
            _ => 44.,
        };
        if detail.is_empty() {
            return least;
        }
        let h = self.canvas.measure(detail, Hint, self.label_width(row)).1;
        (h + 38.).max(least)
    }
    fn row(&mut self, i: usize, row: &Row, detail: &str, h: f32) {
        let (c, f, y) = (self.canvas, self.frame, self.y);
        if row.kind == Kind::Theme {
            return self.themes(y);
        }
        let mid = y + h * 0.5;
        let mut x = LEFT + PAD;
        if !row.icon.is_empty() {
            c.symbol(row.icon, rect(x, mid - 9., 18., 18.), t().primary);
            x += 32.;
        }
        let w = self.label_width(row);
        let top = if detail.is_empty() {
            mid - 10.
        } else {
            y + 10.
        };
        c.text(&row.label, rect(x, top, w, 20.), Label, Left, t().text);
        if let Some((label, tone)) = row.tag {
            let after = x + c.measure(&row.label, Label, 8192.).0 + 8.;
            ui::tag(c, after, top + 10., label, tone);
        }
        let value = self.ui.value(&row.key);
        if !detail.is_empty() {
            let area = rect(x, top + 21., w, y + h - top - 26.);
            if row.kind == Kind::Font {
                c.sample(detail, area, &value, t().soft);
            } else {
                c.text(detail, area, Hint, Left, t().soft);
            }
        }
        let button = rect(RIGHT - 104., mid - 15., 104., 30.);
        match row.kind {
            Kind::Toggle => {
                ui::switch(c, RIGHT - ui::SWITCH.0, mid, value == "1");
                self.hits.push((rect(LEFT, y, WIDTH, h), Op::Field(i)));
            }
            Kind::Module(at, visible) => self.module(i, at, visible, mid),
            Kind::Shortcut | Kind::ReadOnly => self.shortcut(i, row, mid),
            Kind::Integer(_, _, suffix) => {
                let r = rect(RIGHT - 118., mid - 14., 80., 28.);
                self.field(i, r, &value, "");
                let unit = rect(r.right + 8., mid - 14., 34., 28.);
                c.text(suffix, unit, Label, Left, t().soft);
            }
            Kind::Font => {
                let r = rect(RIGHT - 210., mid - 15., 210., 30.);
                self.field(i, r, &value, "");
                let arrow = rect(r.right - 22., mid - 6., 12., 12.);
                c.symbol("ChevronDown", arrow, t().soft);
            }
            Kind::Text => {
                self.field(
                    i,
                    rect(RIGHT - 300., mid - 15., 300., 30.),
                    &value,
                    "未填写",
                );
            }
            Kind::Paragraph => {
                let r = rect(RIGHT - 300., mid - 34., 300., 68.);
                self.field(i, r, &value, "例如：保留产品名，不翻译代码");
            }
            Kind::Secret => {
                self.field(
                    i,
                    rect(RIGHT - 300., mid - 15., 264., 30.),
                    &value,
                    "未填写",
                );
                let eye = rect(RIGHT - 30., mid - 15., 30., 30.);
                let tint = if self.ui.reveal {
                    t().primary
                } else {
                    t().soft
                };
                ui::icon_button(c, eye, "Eye", tint, over(f, eye));
                self.hits.push((eye, Op::Reveal));
            }
            Kind::Path => {
                self.field(
                    i,
                    rect(RIGHT - 330., mid - 15., 254., 30.),
                    &value,
                    "默认位置",
                );
                let r = rect(RIGHT - 68., mid - 15., 68., 30.);
                f.button(c, r, "选择…", false);
                self.hits.push((r, Op::Browse(i)));
            }
            Kind::Corner => {
                let r = rect(RIGHT - 264., mid - 15., 264., 30.);
                let cells = ui::segments(r, CORNERS.len());
                let hover = cells.iter().position(|&cell| over(f, cell));
                ui::segmented(c, r, &CORNERS, value.parse().ok(), hover);
                for (n, cell) in cells.into_iter().enumerate() {
                    self.hits.push((cell, Op::Corner(n)));
                }
            }
            Kind::Scale => self.scale(&value, mid),
            Kind::ClearHistory => {
                ui::button(c, button, &row.default, ui::Kind::Danger, over(f, button));
                self.hits.push((button, Op::Field(i)));
            }
            _ => {
                f.button(c, button, &row.default, row.kind == Kind::CheckUpdate);
                self.hits.push((button, Op::Field(i)));
            }
        }
    }
    fn field(&mut self, i: usize, r: Rect, value: &str, placeholder: &str) {
        ui::field(self.canvas, r, value, placeholder, over(self.frame, r));
        self.hits.push((r, Op::Field(i)));
    }
    fn scale(&mut self, value: &str, mid: f32) {
        let (c, pct) = (self.canvas, self.ui.pct);
        let auto = value.parse::<f32>().unwrap_or_default() == 0.;
        let track = scale_track(mid);
        ui::slider(c, track, (pct as f32 - 80.) / 120., over(self.frame, track));
        if auto {
            c.dim(rect(track.left - 2., mid - 15., 124., 30.), t().card);
        } else {
            self.hits.push((track, Op::Slider));
        }
        let text = if auto {
            "自动".into()
        } else {
            format!("{pct}%")
        };
        let r = rect(track.right + 4., mid - 12., 44., 24.);
        c.text(&text, r, Label, Right, t().text);
        let r = rect(RIGHT - 78., mid - 12., 36., 24.);
        c.text("自动", r, Small, Right, t().soft);
        ui::switch(c, RIGHT - ui::SWITCH.0, mid, auto);
        self.hits
            .push((rect(RIGHT - 76., mid - 15., 76., 30.), Op::Auto));
    }
    fn module(&mut self, i: usize, at: usize, visible: bool, mid: f32) {
        let (c, last) = (self.canvas, self.ui.order().len() - 1);
        for (x, symbol, on, op) in [
            (RIGHT - 112., "ChevronUp", at > 0, Op::Move(at, false)),
            (RIGHT - 84., "ChevronDown", at < last, Op::Move(at, true)),
        ] {
            let r = rect(x, mid - 13., 26., 26.);
            if on && over(self.frame, r) {
                c.fill(r, t().control_radius, t().hover);
            }
            let tint = if on { t().soft } else { t().border };
            c.symbol(symbol, ui::centered(r, 12., 12.), tint);
            if on {
                self.hits.push((r, op));
            }
        }
        if visible {
            let on = self.ui.read(&self.ui.row(i).key) == "1";
            ui::switch(c, RIGHT - ui::SWITCH.0, mid, on);
            let r = rect(RIGHT - 44., mid - 16., 52., 32.);
            self.hits.push((r, Op::Field(i)));
        }
    }
    fn shortcut(&mut self, i: usize, row: &Row, mid: f32) {
        let (c, f) = (self.canvas, self.frame);
        let fixed = row.kind == Kind::ReadOnly;
        let code = self.ui.read(&row.key).parse().unwrap_or_default();
        let set = code != 0 || fixed;
        let label = if fixed {
            row.default.clone()
        } else if set {
            desktop::shortcut_name(code)
        } else if row.key == "Screenshot.GameBarHotkey" {
            "默认 Win+Alt+PrtScn".into()
        } else {
            "未设置".into()
        };
        let mut right = RIGHT;
        if !fixed {
            if set {
                let clear = rect(right - 26., mid - 13., 26., 26.);
                if over(f, clear) {
                    c.fill(clear, t().control_radius, t().hover);
                }
                c.symbol("Close", ui::centered(clear, 12., 12.), t().soft);
                self.hits.push((clear, Op::Clear(i)));
                right -= 30.;
            }
            let change = rect(right - 48., mid - 13., 48., 26.);
            let word = if set { "修改" } else { "设置" };
            ui::button(c, change, word, ui::Kind::Plain, over(f, change));
            self.hits.push((change, Op::Field(i)));
            right -= 54.;
        }
        let font = if set { Key } else { Small };
        let w = (c.measure(&label, font, 8192.).0 + 16.).min(150.);
        let chip = rect(right - w, mid - 12., w, 24.);
        if set {
            c.fill(chip, t().control_radius, t().raised);
        }
        let tint = if set { t().text } else { t().faint };
        c.text(&label, chip, font, Center, tint);
        if !fixed {
            self.hits.push((chip, Op::Field(i)));
        }
    }
    /// One miniature window per theme, painted with that theme's own tokens.
    fn themes(&mut self, y: f32) {
        let c = self.canvas;
        let current = self.ui.read(theme::PREF);
        let light = prefs::system_light();
        let w = (WIDTH - PAD * 2. - 36.) / 4.;
        for (n, (value, label, caption)) in theme::CHOICES.iter().enumerate() {
            let p = theme::resolve(Some(value), light);
            let r = rect(LEFT + PAD + n as f32 * (w + 12.), y + 16., w, 76.);
            let area = rect(r.left, r.top, w, 116.);
            let on = current == *value;
            if on || over(self.frame, area) {
                let ring = if on { t().primary } else { t().outline };
                c.fill(ui::inset(r, -4.), 12., ring);
                c.fill(ui::inset(r, -2.), 10., t().card);
            }
            ui::outlined(c, r, 8., p.bg, p.border);
            let card = rect(r.left + 9., r.top + 10., w - 18., 32.);
            ui::outlined(c, card, 5., p.card, p.border);
            let (x, top) = (card.left + 8., card.top);
            c.fill(rect(x, top + 9., 32., 4.), 2., p.text);
            c.fill(rect(x, top + 19., 22., 4.), 2., p.soft);
            let switch = rect(card.right - 28., top + 10., 20., 12.);
            c.fill(switch, 6., p.switch_on);
            let knob = rect(switch.right - 10., switch.top + 2., 8., 8.);
            c.fill(knob, 4., p.knob_on);
            let bar = rect(r.left + 9., r.bottom - 20., w - 18., 8.);
            c.fill(bar, 4., p.switch_off);
            c.fill(rect(bar.left, bar.top, (w - 18.) * 0.6, 8.), 4., p.primary);
            let font = if on { Heading } else { Label };
            let r = rect(r.left, r.bottom + 7., w, 18.);
            c.text(label, r, font, Center, t().text);
            let r = rect(r.left, r.bottom, w, 16.);
            c.text(caption, r, Small, Center, t().soft);
            self.hits.push((area, Op::Theme(n)));
        }
    }
    fn banner(&mut self) {
        let c = self.canvas;
        ui::card(c, rect(LEFT, self.y, WIDTH, 84.));
        if let Ok(bitmap) = c.bitmap(include_bytes!("../../../src/app.png"), 88) {
            let r = rect(LEFT + 20., self.y + 20., 44., 44.);
            c.picture(&bitmap, r, 1., (0., 0.));
        }
        let r = rect(LEFT + 80., self.y + 17., 400., 26.);
        c.text("OneBox", r, Number, Left, t().text);
        c.text(
            concat!(
                "版本 ",
                env!("CARGO_PKG_VERSION"),
                " · Windows 桌面悬浮工具箱"
            ),
            rect(LEFT + 80., self.y + 44., 400., 20.),
            Label,
            Left,
            t().soft,
        );
        self.y += 100.;
    }
    fn changelog(&mut self) {
        let c = self.canvas;
        let r = rect(LEFT + 4., self.y, WIDTH - 8., 20.);
        c.text("更新记录", r, Heading, Left, t().soft);
        self.y += 26.;
        for line in include_str!("../../../CHANGELOG.md")
            .lines()
            .skip(1)
            .filter(|s| !s.trim().is_empty())
        {
            let title = line.starts_with("## ");
            let section = line.starts_with("### ");
            let s = line
                .trim_start_matches('#')
                .trim()
                .replace("**", "")
                .replace('\x60', "");
            let w = WIDTH - PAD * 2.;
            let h = if title || section {
                28.
            } else {
                c.measure(&s, Hint, w).1 + 7.
            };
            if self.y + h >= TOP && self.y <= BOTTOM {
                c.fill(rect(LEFT, self.y, WIDTH, h), 0., t().card);
                let (font, tint) = if title {
                    (Brand, t().accent_text)
                } else if section {
                    (Heading, t().text)
                } else {
                    (Hint, t().soft)
                };
                let r = rect(LEFT + PAD, self.y + 3., w, h - 3.);
                c.text(&s, r, font, Left, tint);
            }
            self.y += h;
        }
    }
}
impl Settings {
    pub(super) fn draw_sidebar(&self, c: &Canvas, f: Frame) {
        ui::window(c, f.width, f.height);
        let h = f.height - 2.;
        c.fill(rect(1., 1., SIDE, h), t().window_radius - 1., t().sidebar);
        c.fill(rect(SIDE - 20., 1., 21., h), 0., t().sidebar);
        c.line((SIDE + 1., 1.), (SIDE + 1., h), 1., t().border);
        ui::logo(c, 20., 17.);
        let r = rect(46., 10., SIDE - 56., 32.);
        c.text("OneBox 设置", r, Brand, Left, t().text);
        for (i, page) in PAGES.iter().enumerate() {
            let r = nav(i);
            if i == 0 || PAGES[i - 1].group != page.group {
                let r = rect(20., r.top - 24., 120., 20.);
                c.text(page.group, r, Small, Left, t().faint);
            }
            let on = i == self.tab;
            if on {
                c.fill(r, t().control_radius, t().selected);
            } else if over(f, r) {
                c.fill(r, t().control_radius, t().hover);
            }
            let tint = if on { t().primary } else { t().soft };
            c.symbol(page.icon, rect(r.left + 10., r.top + 8., 16., 16.), tint);
            c.text(
                page.title,
                rect(r.left + 36., r.top, 120., 32.),
                if on { Heading } else { Label },
                Left,
                t().text,
            );
        }
        let r = rect(LEFT, 10., 300., 32.);
        c.text(PAGES[self.tab].title, r, Number, Left, t().text);
        if self.tab == 2 {
            let (label, tone) = if self.installed {
                ("OneBoxSvc 已接管特权清理", ui::Tone::Success)
            } else {
                ("OneBoxSvc 未安装", ui::Tone::Warn)
            };
            let w = c.measure(label, Small, 240.).0 + 14.;
            ui::tag(c, f.width - 48. - w, 26., label, tone);
        }
        f.close_button(c);
    }
    pub(super) fn draw_page(&self, c: &Canvas, f: Frame, hits: &mut Vec<(Rect, Op)>) -> f32 {
        let start = TOP + 4. - self.scroll;
        let mut p = Painter {
            ui: self,
            canvas: c,
            frame: f,
            hits,
            y: start,
        };
        if self.tab == 8 {
            p.banner();
        }
        let mut first = 0;
        for section in &self.sections {
            p.section(section, first);
            first += section.rows.len();
        }
        match self.tab {
            6 => return self.draw_metrics(c, f, p.hits, p.y) - start + 12.,
            8 => p.changelog(),
            _ => {}
        }
        p.y - start + 8.
    }
}

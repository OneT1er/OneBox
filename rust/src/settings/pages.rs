use super::*;
use std::collections::BTreeSet;
use windows::Win32::Graphics::Gdi::*;

pub(super) fn fonts(hwnd: HWND, old: &str) -> Result<Option<String>> {
    unsafe extern "system" fn collect(
        font: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        param: LPARAM,
    ) -> i32 {
        let face = unsafe { &(*font).lfFaceName };
        let name = String::from_utf16_lossy(
            &face[..face.iter().position(|&c| c == 0).unwrap_or(face.len())],
        );
        if !name.is_empty() && !name.starts_with('@') {
            unsafe { &mut *(param.0 as *mut BTreeSet<String>) }.insert(name);
        }
        1
    }
    let mut names = BTreeSet::<String>::new();
    let font = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    unsafe {
        let dc = GetDC(Some(hwnd));
        EnumFontFamiliesExW(
            dc,
            &font,
            Some(collect),
            LPARAM(&mut names as *mut _ as isize),
            0,
        );
        ReleaseDC(Some(hwnd), dc);
    }
    let mut menu = Popup::new()?;
    for name in names {
        menu.item(&name, name == old, name.clone())?;
    }
    Ok(menu.pick(hwnd))
}
pub(super) fn checkbox(c: &Canvas, x: f32, y: f32, checked: bool) {
    c.fill(
        rect(x, y - 8., 16., 16.),
        4.,
        if checked { t().primary } else { t().disabled },
    );
    if checked {
        c.line((x + 3., y), (x + 7., y + 4.), 1.8, t().bg);
        c.line((x + 7., y + 4.), (x + 13., y - 4.), 1.8, t().bg);
    } else {
        c.fill(rect(x + 1., y - 7., 14., 14.), 3., t().bg);
    }
}
fn switch(c: &Canvas, x: f32, y: f32, checked: bool) {
    c.fill(
        rect(x, y - 9., 34., 18.),
        9.,
        if checked { t().primary } else { t().switch_off },
    );
    c.fill(
        rect(x + if checked { 18. } else { 2. }, y - 7., 14., 14.),
        7.,
        if checked { t().knob_on } else { t().knob_off },
    );
}
fn risk(c: &Canvas, x: f32, y: f32) {
    let r = rect(x, y - 9., 58., 18.);
    c.fill(r, 5., t().warn_surface);
    c.text("可能卡顿", r, Small, Center, t().warn);
}

struct Page<'a> {
    ui: &'a Settings,
    canvas: &'a Canvas,
    frame: Frame,
    hits: &'a mut Vec<(Rect, Op)>,
    y: f32,
}
impl Page<'_> {
    fn hint(&mut self, s: &str) {
        self.canvas
            .text(s, rect(LEFT, self.y + 6., WIDTH, 38.), Hint, Left, t().soft);
        self.y += 42.;
    }
    fn caption(&mut self, i: usize) {
        self.canvas.text(
            &self.ui.rows[i].label,
            rect(LEFT, self.y, WIDTH, 22.),
            Heading,
            Left,
            t().soft,
        );
        self.y += 26.;
    }
    fn modules(&mut self) {
        let c = self.canvas;
        self.caption(0);
        c.fill(rect(LEFT, self.y, WIDTH, 198.), 9., t().card);
        for (n, row) in self.ui.rows[1..10].iter().enumerate() {
            let x = LEFT + (n % 2) as f32 * 193.;
            let y = self.y + 4. + (n / 2) as f32 * 38.;
            let r = rect(x + 4., y, 185., 38.);
            self.hits.push((r, Op::Field(n + 1)));
            if over(self.frame, r) {
                c.fill(r, 6., t().raised);
            }
            c.text(
                &row.label,
                rect(x + 12., y, 128., 38.),
                Label,
                Left,
                t().text,
            );
            switch(c, x + 147., y + 19., self.ui.read(&row.key) == "1");
        }
        self.y += 198.;
        self.hint("关闭板块会同时停用对应的后台功能和快捷键。「截图文件夹」只控制入口，截图功能在「截图」页设置。");
        self.y += 10.;
        self.caption(10);
        self.card(&[(11, 46.), (12, 46.)]);
    }
    fn shortcut(&mut self, i: usize, mid: f32) {
        let c = self.canvas;
        let row = &self.ui.rows[i];
        let fixed = matches!(row.kind, ReadOnly);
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
        let mut right = 530.;
        if !fixed {
            if set {
                right -= 28.;
                let clear = rect(right + 2., mid - 13., 26., 26.);
                if over(self.frame, clear) {
                    c.fill(clear, 6., t().raised);
                }
                self.hits.push((clear, Op::Clear(i)));
                c.symbol("Close", rect(right + 9., mid - 6., 12., 12.), t().soft);
            }
            right -= 43.;
            let change = rect(right, mid - 13., 43., 26.);
            if over(self.frame, change) {
                c.fill(change, 5., t().raised);
            }
            c.text(
                if set { "修改" } else { "设置" },
                change,
                Label,
                Center,
                if set { t().soft } else { t().primary },
            );
            self.hits.push((change, Op::Field(i)));
            right -= 6.;
        }
        let width =
            (c.measure(&label, if set { Key } else { Small }, 8192.).0 + 16.).min(right - 294.);
        let chip = rect(right - width, mid - 12., width, 24.);
        if set {
            c.fill(chip, 6., t().raised);
        }
        c.text(
            &label,
            chip,
            if set { Key } else { Small },
            Center,
            if set { t().text } else { t().disabled },
        );
        if !fixed {
            self.hits.push((chip, Op::Field(i)));
        }
    }
    fn card(&mut self, rows: &[(usize, f32)]) {
        self.canvas.fill(
            rect(LEFT, self.y, WIDTH, rows.iter().map(|r| r.1).sum()),
            9.,
            t().card,
        );
        for (n, &(i, h)) in rows.iter().enumerate() {
            if n > 0 {
                self.canvas
                    .line((168., self.y), (530., self.y), 1., t().raised);
            }
            self.row(i, h);
            self.y += h;
        }
    }
    fn row(&mut self, i: usize, h: f32) {
        let ui = self.ui;
        let row = &ui.rows[i];
        let c = self.canvas;
        let y = self.y;
        let mid = y + h * 0.5;
        let r = rect(LEFT + 3., y + 1., WIDTH - 6., h - 2.);
        let v = ui.value(&row.key);
        let on = v == "1";
        if ui.tab == 2 && matches!(i, 2 | 4) {
            checkbox(c, 168., mid, on);
            let (prefix, suffix, x) = if i == 2 {
                ("占用率达到", "% 时清理", 260.)
            } else {
                ("每", "分钟清理一次", 212.)
            };
            c.text(prefix, rect(192., y, x - 194., h), Label, Left, t().text);
            let area = rect(x, mid - 14., 62., 28.);
            field(c, self.frame, area, ui.read(&ui.rows[i + 1].key));
            c.text(suffix, rect(x + 70., y, 148., h), Label, Left, t().text);
            self.hits.extend([
                (rect(164., y, x - 166., h), Op::Field(i)),
                (area, Op::Field(i + 1)),
            ]);
            return;
        }
        if ui.tab == 2 && i >= 8 {
            const TIPS: [&str; machine::CLEAN_AREAS.len()] = [
                "释放各进程的工作集（已加载到物理内存的代码与数据），把未使用的页面交还系统。",
                "归还系统文件缓存：Windows 用来加速文件读取的内存被释放回可用池。",
                "只清理低优先级的 standby 页（影响小、释放慢但稳定）。",
                "清空整个 standby（备用）列表，包括所有优先级缓存的页面。",
                "把已修改但尚未写回磁盘的脏页刷盘后转入可用列表。",
                "Windows 8.1 及以上：归还注册表配置单元的缓存内存。",
                "Windows 10 及以上：合并相同内容的物理内存页（内存压缩 / 共享）。",
            ];
            if over(self.frame, r) {
                c.fill(r, 6., t().raised);
            }
            checkbox(c, 168., mid, on);
            c.text(
                &row.label,
                rect(192., y + 6., 200., 18.),
                Label,
                Left,
                t().text,
            );
            if machine::disruptive_option(&row.key) {
                risk(c, 296., y + 15.);
            }
            c.text(
                TIPS[i - 8],
                rect(192., y + 26., 338., h - 28.),
                Hint,
                Left,
                t().soft,
            );
            self.hits.push((r, Op::Field(i)));
            return;
        }
        if ui.tab == 3 && matches!(row.kind, Text | Secret) {
            let secret = matches!(row.kind, Secret);
            c.text(
                &row.label,
                rect(168., y + 6., 350., 18.),
                Small,
                Left,
                t().soft,
            );
            if secret {
                c.text(
                    " · 必填",
                    rect(208., y + 6., 70., 18.),
                    Small,
                    Left,
                    t().danger,
                );
            }
            let area = rect(168., y + 28., if secret { 326. } else { 362. }, h - 38.);
            field(c, self.frame, area, &v);
            self.hits.push((area, Op::Field(i)));
            if secret {
                let eye = rect(500., y + 28., 30., 30.);
                if over(self.frame, eye) {
                    c.fill(eye, 6., t().raised);
                }
                c.text(
                    if ui.reveal { "\u{ed1a}" } else { "\u{e7b3}" },
                    eye,
                    Icon,
                    Center,
                    t().soft,
                );
                self.hits.push((eye, Op::Reveal));
            }
            return;
        }
        let auto_scale;
        let desc = match row.key.as_str() {
            "App.FontFamily" => "OneBox 预览 1234",
            "WindowScale.Factor" => {
                let m = desktop::monitor(ui.owner).rcMonitor;
                let scale = crate::panel::scale(96, m.right - m.left, m.bottom - m.top, None);
                auto_scale = format!("自动时为 {:.0}%", scale * 100.);
                &auto_scale
            }
            "LockPosition" => "锁定后切换分辨率也不会移动窗口",
            "AutoCollapseDelay" => "0 表示立即折叠",
            "AutoStart.Enabled" => {
                if ui.installed {
                    "登录后在托盘中运行 · OneBoxSvc 已安装"
                } else {
                    "登录后在托盘中运行 · OneBoxSvc 未安装，将使用注册表启动"
                }
            }
            "AutoCleanAllowFreezes" => "关闭时，自动清理会跳过下方标了「可能卡顿」的区域",
            "Screenshot.ToastPosition" => "显示在截图时前台应用所在屏幕，悬停时暂停关闭",
            "Screenshot.ToastCompact" => "小缩略图，更少占屏",
            "Screenshot.ToastExcludeFromCapture" => {
                "启用系统截图排除，OneBox 再次截图前会关闭旧通知。部分游戏或第三方截图工具可能不支持排除。"
            }
            "Screenshot.ExternalTakeoverEnabled" => {
                "在游戏中按 Game Bar、Steam 或显卡工具的实体截图键，OneBox 会监听新图片、复制归档并弹出提示。支持子目录。"
            }
            "Screenshot.GameBarHotkey" => "需与 Game Bar 使用相同快捷键，建议选择不含 Win 的组合。",
            STUDIO => "悬浮窗的 OneMic 图标可打开音频工作台",
            _ if matches!(row.kind, ClearHistory) => "文本和图片都在本机加密保存",
            _ if matches!(row.kind, ReadOnly) => "全局快捷键，固定",
            _ => "",
        };
        if matches!(row.kind, Toggle) && over(self.frame, r) {
            c.fill(r, 6., t().raised);
        }
        let center = if desc.is_empty() {
            mid
        } else if matches!(row.kind, Corner) {
            mid - 15.
        } else {
            y + 17.
        };
        let label = if row.key == "Screenshot.ExternalTakeoverEnabled" {
            "启用外部截图接管（不模拟按键）"
        } else {
            &row.label
        };
        c.text(
            label,
            rect(168., center - 10., 274., 20.),
            Label,
            Left,
            t().text,
        );
        if !desc.is_empty() {
            let width = match row.kind {
                Corner => 226.,
                ClearHistory => 248.,
                Shortcut => 362.,
                _ => 316.,
            };
            let area = rect(168., center + 11., width, h - (center - y) - 12.);
            if row.key == "App.FontFamily" {
                c.sample(desc, area, &v, t().soft);
            } else {
                c.text(desc, area, Hint, Left, t().soft);
            }
        }
        match row.kind {
            Toggle => {
                if row.key == "AutoCleanAllowFreezes" {
                    risk(c, 296., center);
                }
                switch(c, 496., mid, on);
                self.hits.push((r, Op::Field(i)));
            }
            Shortcut | ReadOnly => {
                self.shortcut(i, if desc.is_empty() { mid } else { center + 2. })
            }
            Text => {
                let a = rect(340., mid - 15., 190., 30.);
                c.fill(a, 6., t().raised);
                c.text(&v, rect(350., mid - 15., 152., 30.), Label, Left, t().text);
                c.symbol("ChevronDown", rect(508., mid - 6., 12., 12.), t().soft);
                self.hits.push((a, Op::Field(i)));
            }
            Scale => {
                let auto = v.parse::<f32>().unwrap_or_default() == 0.;
                let x = 316. + (ui.pct as f32 - 80.) * 110. / 120.;
                c.fill(rect(316., mid - 2., 110., 4.), 2., t().outline);
                if !auto {
                    c.fill(rect(316., mid - 2., x - 316., 4.), 2., t().primary);
                    self.hits
                        .push((rect(310., mid - 14., 122., 28.), Op::Slider));
                }
                c.fill(
                    rect(x - 6., mid - 6., 12., 12.),
                    6.,
                    if auto { t().disabled } else { t().primary },
                );
                let s = if auto {
                    "自动".into()
                } else {
                    format!("{}%", ui.pct)
                };
                c.text(&s, rect(433., mid - 12., 39., 24.), Label, Right, t().text);
                checkbox(c, 484., mid, auto);
                c.text(
                    "自动",
                    rect(506., mid - 12., 26., 24.),
                    Label,
                    Left,
                    t().text,
                );
                self.hits.push((rect(479., mid - 15., 55., 30.), Op::Auto));
            }
            Integer(_, _, suffix) => {
                let x = if ui.tab == 4 { 388. } else { 444. };
                let a = rect(x, mid - 14., 62., 28.);
                field(c, self.frame, a, &v);
                c.text(
                    if ui.tab == 4 {
                        "秒（1–30）"
                    } else {
                        suffix
                    },
                    rect(x + 70., mid - 14., 80., 28.),
                    Label,
                    Left,
                    t().text,
                );
                self.hits.push((a, Op::Field(i)));
            }
            Corner => {
                for (n, &s) in CORNERS.iter().enumerate() {
                    let a = rect(
                        474. - (n % 2) as f32 * 60.,
                        mid + 2. - (n / 2) as f32 * 44.,
                        56.,
                        40.,
                    );
                    let active = v.parse::<usize>().unwrap_or(0) == n;
                    c.fill(
                        a,
                        6.,
                        if active {
                            t().primary
                        } else if over(self.frame, a) {
                            t().outline
                        } else {
                            t().raised
                        },
                    );
                    c.text(s, a, Small, Center, if active { t().bg } else { t().text });
                    self.hits.push((a, Op::Corner(n)));
                }
            }
            Path => {
                let area = rect(278., mid - 15., 190., 30.);
                field(c, self.frame, area, &v);
                if v.is_empty() {
                    c.text(
                        "默认位置",
                        rect(286., mid - 15., 175., 30.),
                        Label,
                        Left,
                        t().disabled,
                    );
                }
                let a = rect(474., mid - 15., 56., 30.);
                self.frame.button(c, a, "浏览…", false);
                self.hits.extend([(area, Op::Field(i)), (a, Op::Browse(i))]);
            }
            PreviewToast | ClearHistory => {
                let a = rect(442., mid - 15., 88., 30.);
                if matches!(row.kind, ClearHistory) {
                    c.fill(
                        a,
                        6.,
                        if over(self.frame, a) {
                            t().danger_surface
                        } else {
                            t().danger_surface
                        },
                    );
                    c.text(&row.default, a, Label, Center, t().danger);
                } else {
                    self.frame.button(c, a, &row.default, false);
                }
                self.hits.push((a, Op::Field(i)));
            }
            _ => {}
        }
    }

    fn game(&mut self, group: usize, i: usize, title: &str, summary: &str) {
        let c = self.canvas;
        let enabled = self.ui.read(&self.ui.rows[i].key) == "1";
        let open = self.ui.expanded[group];
        let head = rect(LEFT, self.y, WIDTH, 50.);
        self.hits.push((head, Op::Expand(group)));
        c.fill(
            head,
            8.,
            if over(self.frame, head) {
                t().raised
            } else {
                t().card
            },
        );
        c.text(
            title,
            rect(168., self.y + 6., 326., 19.),
            Label,
            Left,
            t().text,
        );
        c.text(
            &format!("{summary} · {}", if enabled { "已开启" } else { "未开启" }),
            rect(168., self.y + 26., 326., 18.),
            Small,
            Left,
            t().soft,
        );
        c.symbol(
            if open { "ChevronDown" } else { "ChevronRight" },
            rect(516., self.y + 19., 12., 12.),
            t().soft,
        );
        self.y += 51.;
        if open {
            let start = self.hits.len();
            let dim_from = self.y + if group == 0 { 44. } else { 86. };
            if group == 0 {
                self.card(&[(10, 44.), (11, 48.), (12, 60.)]);
            } else {
                self.card(&[(13, 86.), (14, 48.)]);
            }
            if !enabled {
                self.hits.truncate(start + 1);
                c.dim(rect(LEFT, dim_from, WIDTH, self.y - dim_from), t().card);
            }
        }
        self.y += 4.;
    }
    fn about(&mut self) {
        let c = self.canvas;
        c.fill(rect(LEFT, self.y, WIDTH, 86.), 9., t().card);
        if let Ok(bitmap) = c.bitmap(include_bytes!("../../../src/app.png"), 88) {
            c.picture(&bitmap, rect(176., self.y + 21., 44., 44.), 1., (0., 0.));
        }
        c.text(
            "OneBox",
            rect(236., self.y + 18., 280., 26.),
            Number,
            Left,
            t().text,
        );
        c.text(
            concat!(
                "版本 ",
                env!("CARGO_PKG_VERSION"),
                " · Windows 桌面悬浮工具箱"
            ),
            rect(236., self.y + 44., 300., 20.),
            Label,
            Left,
            t().soft,
        );
        self.y += 98.;
        for (i, row) in self.ui.rows.iter().enumerate() {
            let r = rect(LEFT + i as f32 * 104., self.y, 96., 32.);
            self.frame.button(c, r, &row.default, i == 0);
            self.hits.push((r, Op::Field(i)));
        }
        self.y += 46.;
        c.text(
            "更新记录",
            rect(LEFT, self.y, WIDTH, 22.),
            Heading,
            Left,
            t().soft,
        );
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
            let h = if title || section {
                28.
            } else {
                c.measure(&s, Hint, 362.).1 + 7.
            };
            if self.y + h >= TOP && self.y <= BOTTOM {
                c.fill(rect(LEFT, self.y, WIDTH, h), 0., t().card);
                c.text(
                    &s,
                    rect(168., self.y + 3., 362., h - 3.),
                    if title {
                        Brand
                    } else if section {
                        Heading
                    } else {
                        Hint
                    },
                    Left,
                    if title {
                        t().primary
                    } else if section {
                        t().text
                    } else {
                        t().soft
                    },
                );
            }
            self.y += h;
        }
    }
}
impl Settings {
    pub(super) fn draw_page(&self, c: &Canvas, f: Frame, hits: &mut Vec<(Rect, Op)>) -> f32 {
        let start = TOP - self.scroll;
        let mut p = Page {
            ui: self,
            canvas: c,
            frame: f,
            hits,
            y: start,
        };
        if self.tab != 8 {
            c.text(
                TABS[self.tab],
                rect(LEFT, start, 165., 30.),
                Number,
                Left,
                t().text,
            );
            p.y += 40.;
        }
        match self.tab {
            0 => {
                p.caption(0);
                p.card(&[(1, 56.), (2, 56.)]);
                p.y += 12.;
                p.caption(3);
                p.card(&[(4, 44.), (5, 56.)]);
                p.y += 12.;
                p.caption(6);
                p.card(&[(7, 44.), (8, 56.), (9, 44.)]);
                p.y += 12.;
                p.caption(10);
                p.card(&[(11, if self.installed { 56. } else { 68. })]);
            }
            1 => p.modules(),
            2 => {
                let (s, tint) = if self.installed {
                    ("OneBoxSvc 已接管特权清理", t().success)
                } else {
                    ("OneBoxSvc 未安装", t().warn)
                };
                c.text(s, rect(300., start, 242., 30.), Small, Right, tint);
                p.caption(0);
                p.card(&[(1, 44.), (2, 44.), (4, 44.), (6, 56.)]);
                p.y += 12.;
                p.caption(7);
                p.card(&[
                    (8, 64.),
                    (9, 64.),
                    (10, 50.),
                    (11, 50.),
                    (12, 50.),
                    (13, 50.),
                    (14, 64.),
                ]);
            }
            3 => {
                p.caption(0);
                p.card(&[(1, 68.), (2, 68.), (3, 94.)]);
                p.y += 14.;
                p.caption(4);
                p.card(&[(5, 56.), (6, 46.)]);
            }
            4 => {
                p.caption(0);
                p.card(&[(1, 46.), (2, 48.)]);
                p.y += 12.;
                p.caption(3);
                p.card(&[(4, 100.), (5, 44.), (6, 54.), (7, 70.), (8, 44.)]);
                p.y += 12.;
                p.caption(9);
                p.game(0, 10, "Game Bar 截图回退", "HDR / 全屏游戏");
                p.game(1, 13, "外部截图接管", "反作弊游戏 · 不模拟按键");
            }
            5 => p.card(&[(0, 46.), (1, 56.)]),
            6 => return self.draw_metrics(c, f, p.hits, p.y) - start + 8.,
            7 => {
                p.card(&[(0, 56.)]);
                p.y += 14.;
                p.caption(1);
                p.card(&[(2, 46.), (3, 46.), (4, 46.), (5, 46.), (6, 46.)]);
                p.hint("音效板每条音效的快捷键在 OneMic 窗口里设置，Ctrl+Shift+0 停止音效。");
            }
            _ => p.about(),
        }
        p.y - start + 4.
    }
}

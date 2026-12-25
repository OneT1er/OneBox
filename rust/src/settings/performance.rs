use super::*;
use crate::{history, wire::Sensor};
pub(super) const CATEGORIES: [&str; 6] = ["CPU 芯片", "GPU 显卡", "主板", "内存条", "硬盘", "其他"];
pub(super) const TYPES: [&str; 3] = ["Temperature", "Fan", "Control"];
pub(super) const ICONS: [(&str, &str); 10] = [
    ("cpu", "Cpu"),
    ("gpu", "Gpu"),
    ("hot", "Hot"),
    ("vram", "Vram"),
    ("dram", "Dram"),
    ("disk", "Disk"),
    ("fan", "Fan"),
    ("ctrl", "Control"),
    ("mb", "Motherboard"),
    ("def", "DefaultMetric"),
];
pub(super) fn icon(key: &str) -> &'static str {
    ICONS
        .iter()
        .find(|(id, _)| *id == key)
        .map_or("DefaultMetric", |(_, symbol)| *symbol)
}
pub(super) fn category(hw: &str, icon: &str) -> usize {
    match hw.to_ascii_lowercase().as_str() {
        "cpu" => 0,
        s if s.starts_with("gpu") => 1,
        "motherboard" | "superio" => 2,
        "memory" => 3,
        "storage" => 4,
        "" => match icon {
            "cpu" => 0,
            "gpu" | "vram" => 1,
            "mb" => 2,
            "dram" => 3,
            "disk" => 4,
            _ => 5,
        },
        _ => 5,
    }
}
pub(super) fn sensor_key(s: &Sensor) -> String {
    format!("{}|{}|{}", s.sensor_type, s.hardware_name, s.sensor_name)
}
pub(super) fn kind(key: &str) -> usize {
    match key.split('|').next().unwrap_or_default() {
        "Fan" => 1,
        "Control" => 2,
        _ => 0,
    }
}
fn unit(i: usize) -> &'static str {
    ["°C", " rpm", "%"][i]
}
pub(super) fn reading(value: Option<f32>, ty: usize) -> String {
    value.map_or_else(|| "暂无读数".into(), |v| format!("{v:.0}{}", unit(ty)))
}
#[derive(Default)]
pub(super) struct Groups {
    filter: usize,
    collapsed: std::cell::Cell<Option<u8>>,
}
struct Item<'a> {
    key: &'a str,
    index: usize,
    group: usize,
    ty: usize,
    symbol: &'static str,
    source: String,
    value: Option<f32>,
}
impl<'a> Item<'a> {
    fn new(index: usize, key: &'a str, snapshot: Option<&Snapshot>) -> Option<Self> {
        let mut fields = key.split('|');
        let tag = fields.next()?;
        let hardware = fields.next()?;
        let name = fields.next()?;
        let image = fields.nth(1).unwrap_or("def");
        let hw = snapshot
            .and_then(|s| {
                s.sensors.iter().find(|v| {
                    v.sensor_type.eq_ignore_ascii_case(tag)
                        && v.hardware_name.eq_ignore_ascii_case(hardware)
                        && v.sensor_name.eq_ignore_ascii_case(name)
                })
            })
            .map_or("", |s| s.hardware_type.as_str());
        let value = snapshot
            .and_then(|s| history::resolve(key, s))
            .and_then(|v| v.value);
        Some(Self {
            key,
            index,
            ty: kind(key),
            group: category(hw, image),
            symbol: icon(image),
            source: format!("{hardware} — {name}"),
            value,
        })
    }
}
fn summary(rows: &[&Item]) -> String {
    (0..3)
        .filter_map(|i| {
            let mut values = rows
                .iter()
                .filter(|r| r.ty == i)
                .filter_map(|r| r.value.map(|n| n.round() as i32));
            let v = values.next()?;
            let (lo, hi) = values.fold((v, v), |(lo, hi), v| (lo.min(v), hi.max(v)));
            Some(if lo == hi {
                format!("{hi}{}", unit(i))
            } else {
                format!("{lo}–{hi}{}", unit(i))
            })
        })
        .collect::<Vec<_>>()
        .join(" · ")
}
fn pin(c: &Canvas, x: f32, y: f32, set: bool) {
    let tint = if set { t().primary } else { t().disabled };
    let outline = [
        (4., 2.),
        (12., 2.),
        (11., 4.),
        (11., 8.),
        (14., 11.),
        (2., 11.),
        (5., 8.),
        (5., 4.),
        (4., 2.),
    ];
    for pair in outline.windows(2) {
        c.line(
            (x + pair[0].0, y + pair[0].1),
            (x + pair[1].0, y + pair[1].1),
            1.25,
            tint,
        );
    }
    if set {
        c.fill(rect(x + 5., y + 2., 6., 8.), 1., tint);
        c.fill(rect(x + 4., y + 9., 8., 2.), 1., tint);
    }
    c.line((x + 8., y + 11.), (x + 8., y + 15.), 1.4, tint);
}
impl Settings {
    pub(super) fn draw_metrics(
        &self,
        c: &Canvas,
        f: Frame,
        hits: &mut Vec<(Rect, Op)>,
        mut y: f32,
    ) -> f32 {
        let state = self.live.borrow();
        let snap = state.snapshot.as_ref();
        let count = |k: &str| {
            snap.map_or(0, |s| {
                s.sensors.iter().filter(|r| r.sensor_type == k).count()
            })
        };
        let stats = if state.loading {
            "正在加载传感器…".into()
        } else if snap.is_none() {
            "传感器目录暂不可用".into()
        } else {
            format!(
                "已发现 {} 温度 · {} 风扇 · {} 控制",
                count(TYPES[0]),
                count(TYPES[1]),
                count(TYPES[2])
            )
        };
        let r = rect(LEFT + 4., y, WIDTH - 8., 20.);
        c.text("监控指标", r, Heading, Left, t().soft);
        c.text(&stats, r, Small, Right, t().soft);
        y += 28.;
        let keys = metrics(self.read(METRICS));
        let items: Vec<_> = keys
            .iter()
            .enumerate()
            .filter_map(|(i, k)| Item::new(i, k, snap))
            .collect();
        let pins: HashSet<_> = self.read(PINNED).split(',').collect();
        let mut closed = self.groups.collapsed.get().unwrap_or(0);
        if self.groups.collapsed.get().is_none() && !state.loading {
            if items.len() > 8 {
                for group in (0..6)
                    .filter(|&g| items.iter().any(|e| e.group == g))
                    .skip(2)
                {
                    closed |= 1 << group;
                }
            }
            self.groups.collapsed.set(Some(closed));
        }
        let filter = self.groups.filter;
        let labels: Vec<_> = ["全部", "温度", "风扇", "控制"]
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let n = items.iter().filter(|it| i == 0 || i == it.ty + 1).count();
                format!("{label} {n}")
            })
            .collect();
        let bar = rect(LEFT, y, 340., 32.);
        let cells = ui::segments(bar, labels.len());
        let hover = cells.iter().position(|&r| over(f, r));
        ui::segmented(c, bar, &labels, Some(filter), hover);
        for (i, r) in cells.into_iter().enumerate() {
            hits.push((r, Op::Filter(i)));
        }
        let add = rect(LEFT + WIDTH - 88., y + 1., 88., 30.);
        hits.push((add, Op::Add));
        f.button(c, add, "添加…", true);
        y += 44.;
        let warn = self.read("Temp.WarnC").parse::<f32>().unwrap_or(80.);
        if items.is_empty() {
            ui::card(c, rect(LEFT, y, WIDTH, 44.));
            c.text(
                "暂无指标，点击上方「添加」选择传感器",
                rect(LEFT + 16., y, 480., 44.),
                Label,
                Left,
                t().soft,
            );
            y += 50.;
        }
        for (i, category) in CATEGORIES.iter().enumerate() {
            let group: Vec<_> = items
                .iter()
                .filter(|it| it.group == i && (filter == 0 || filter == it.ty + 1))
                .collect();
            if group.is_empty() {
                continue;
            }
            let expanded = closed & (1 << i) == 0;
            let h = if expanded {
                40. + group.len() as f32 * 32.
            } else {
                36.
            };
            ui::card(c, rect(LEFT, y, WIDTH, h));
            let r = rect(LEFT, y, WIDTH, 36.);
            hits.push((r, Op::Group(i)));
            if over(f, r) {
                c.fill(ui::inset(r, 2.), t().card_radius - 2., t().hover);
            }
            c.symbol(
                if expanded {
                    "ChevronDown"
                } else {
                    "ChevronRight"
                },
                rect(LEFT + 14., y + 12., 12., 12.),
                t().soft,
            );
            let width = c.measure(category, Heading, 8192.).0;
            c.text(
                category,
                rect(LEFT + 36., y, width + 4., 36.),
                Heading,
                Left,
                t().text,
            );
            c.text(
                &format!("{} 项", group.len()),
                rect(LEFT + 46. + width, y, 60., 36.),
                Small,
                Left,
                t().soft,
            );
            let hot = |it: &Item| it.ty == 0 && it.value.is_some_and(|n| n >= warn);
            if !expanded {
                c.text(
                    &summary(&group),
                    rect(LEFT + 236., y, WIDTH - 252., 36.),
                    Small,
                    Right,
                    if group.iter().any(|it| hot(it)) {
                        t().warn
                    } else {
                        t().soft
                    },
                );
                y += 42.;
                continue;
            }
            y += 36.;
            for it in group {
                let alert = hot(it);
                if alert {
                    c.fill(rect(LEFT + 6., y, WIDTH - 12., 32.), 6., t().warn_surface);
                }
                c.symbol(it.symbol, rect(LEFT + 14., y + 9., 14., 14.), t().soft);
                let label = present_metric(it.key);
                let w = c.measure(label, Label, 8192.).0.min(170.);
                c.text(
                    label,
                    rect(LEFT + 36., y, w + 2., 32.),
                    Label,
                    Left,
                    t().text,
                );
                c.text(
                    &it.source,
                    rect(LEFT + 48. + w, y, 318. - w, 32.),
                    Small,
                    Left,
                    t().faint,
                );
                c.text(
                    &reading(it.value, it.ty),
                    rect(LEFT + 370., y, 90., 32.),
                    if it.value.is_some() { Heading } else { Small },
                    Right,
                    if alert {
                        t().warn
                    } else if it.value.is_none() {
                        t().soft
                    } else {
                        t().text
                    },
                );
                for (x, action) in [
                    (LEFT + 472., Op::Pin(it.index)),
                    (LEFT + 500., Op::More(it.index)),
                ] {
                    let r = rect(x, y + 3., 26., 26.);
                    hits.push((r, action));
                    if over(f, r) {
                        c.fill(r, t().control_radius, t().hover);
                    }
                }
                pin(c, LEFT + 477., y + 8., pins.contains(it.key));
                for j in 0..3 {
                    c.fill(
                        rect(LEFT + 506.5 + j as f32 * 5., y + 14.5, 3., 3.),
                        1.5,
                        t().soft,
                    );
                }
                y += 32.;
            }
            y += 8.;
        }
        c.text(
            "按硬件分组 · ⋯ 菜单可编辑、排序和删除 · 图钉 = 悬浮窗精简态显示",
            rect(LEFT + 4., y, WIDTH - 8., 36.),
            Hint,
            Left,
            t().soft,
        );
        y + 18.
    }
    pub(super) fn metric_action(&mut self, f: Frame, op: Op) -> Result<()> {
        let mut keys = metrics(self.read(METRICS));
        let mut pins: HashSet<String> = self.read(PINNED).split(',').map(String::from).collect();
        match op {
            Op::Group(n) => {
                let mask = self.groups.collapsed.get().unwrap_or(0);
                self.groups.collapsed.set(Some(mask ^ (1 << n)));
                return Ok(());
            }
            Op::Filter(n) => {
                self.groups.filter = n;
                return Ok(());
            }
            Op::Pin(i) => {
                let key = &keys[i];
                if !pins.remove(key) {
                    pins.insert(key.clone());
                }
            }
            Op::More(i) => {
                let mut menu = Popup::new()?;
                menu.item("编辑", false, 0)?;
                if i > 0 {
                    menu.item("上移", false, 1)?;
                }
                if i + 1 < keys.len() {
                    menu.item("下移", false, 2)?;
                }
                menu.separator()?;
                menu.item("删除", false, 3)?;
                match menu.pick(f.hwnd) {
                    Some(0) => {
                        if let Some(key) = picker::edit(f.hwnd, self.live.clone(), &keys, i)? {
                            if pins.remove(&keys[i]) {
                                pins.insert(key.clone());
                            }
                            keys[i] = key;
                        } else {
                            return Ok(());
                        }
                    }
                    Some(1) => keys.swap(i, i - 1),
                    Some(2) => keys.swap(i, i + 1),
                    Some(3) => {
                        if !confirm(
                            f.hwnd,
                            &format!("确定删除指标「{}」？", present_metric(&keys[i])),
                        ) {
                            return Ok(());
                        }
                        keys.remove(i);
                    }
                    _ => return Ok(()),
                }
            }
            Op::Add => {
                let Some(new) = picker::add(f.hwnd, self.live.clone(), &keys)? else {
                    return Ok(());
                };
                keys.extend(new);
            }
            _ => return Ok(()),
        }
        let pinned = keys
            .iter()
            .filter(|key| pins.contains(*key))
            .cloned()
            .collect::<Vec<_>>()
            .join(",");
        let next = keys.join(";");
        let mut changed = Vec::new();
        if self.read(METRICS) != next {
            if !self.preview {
                prefs::set(METRICS, &next)?;
            }
            changed.push(METRICS.to_owned());
        }
        if self.read(PINNED) != pinned {
            if !self.preview
                && let Err(e) = prefs::set(PINNED, &pinned)
            {
                if !changed.is_empty() {
                    prefs::set(METRICS, self.read(METRICS))?;
                }
                return Err(e);
            }
            changed.push(PINNED.to_owned());
        }
        self.current.insert(METRICS.into(), next);
        self.current.insert(PINNED.into(), pinned);
        if !self.preview && !changed.is_empty() {
            (self.notify)(Notification::Apply(changed));
        }
        Ok(())
    }
}

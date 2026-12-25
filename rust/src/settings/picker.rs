//! Both dialogs use the same catalog and sensor identity as the performance page.
use super::performance::{CATEGORIES, ICONS, TYPES, category, kind, reading, sensor_key};
use super::*;
use crate::{history, wire::Sensor};

const TYPE_LABELS: [&str; 3] = ["温度", "风扇转速 RPM", "风扇控制 %"];
const LIST_TOP: f32 = 114.;
const LIST_BOTTOM: f32 = 414.;
const ROW: f32 = 46.;
type Output = Rc<RefCell<Option<Vec<String>>>>;

fn source(id: &str) -> String {
    let mut f = id.split('|').skip(1);
    format!(
        "{} — {}",
        f.next().unwrap_or_default(),
        f.next().unwrap_or_default()
    )
}
fn resolve_id(key: &str, sensors: &[Sensor]) -> Option<String> {
    let mut fields = key.split('|');
    let ty = fields.next()?;
    let hw = fields.next()?;
    let sensor = fields.next()?;
    let mut same = sensors
        .iter()
        .filter(|s| s.sensor_type.eq_ignore_ascii_case(ty) && s.sensor_name == sensor);
    if let Some(s) = same.clone().find(|s| s.hardware_name == hw) {
        return Some(sensor_key(s));
    }
    let first = same.next()?;
    same.next().is_none().then(|| sensor_key(first))
}
fn clean(name: &str) -> String {
    name.replace('|', " ")
        .replace(',', "，")
        .replace(';', "；")
        .trim()
        .to_owned()
}
#[derive(Clone)]
struct Choice {
    id: String,
    default: String,
    name: String,
    icon: String,
}
impl Choice {
    fn from_key(key: &str) -> Self {
        let id = key.split('|').take(3).collect::<Vec<_>>().join("|");
        let default = present_metric(key).to_owned();
        let icon = key.split('|').nth(4).unwrap_or("def").to_owned();
        Self {
            id,
            name: default.clone(),
            default,
            icon,
        }
    }
    fn from_sensor(s: &Sensor, snapshot: &Snapshot) -> Self {
        let id = sensor_key(s);
        if let Some(m) = snapshot
            .metrics
            .iter()
            .find(|m| history::matches(&id, &m.key))
        {
            let mut choice = Self::from_key(&m.key);
            if let Some(icon) = &m.icon {
                choice.icon = icon.clone();
            }
            return choice;
        }
        let (name, icon) = match (kind(&id), category(&s.hardware_type, "")) {
            (1, _) => (&*s.sensor_name, "fan"),
            (2, _) => (&*s.sensor_name, "ctrl"),
            (_, 0) => ("CPU", "cpu"),
            (_, 1) => ("GPU", "gpu"),
            (_, 2) => ("Temp", "mb"),
            (_, 3) => ("Temp", "dram"),
            (_, 4) => ("Temp", "disk"),
            _ => ("Temp", "def"),
        };
        Self {
            id,
            name: name.into(),
            default: name.into(),
            icon: icon.into(),
        }
    }
    fn encode(&self) -> String {
        let mut name = clean(&self.name);
        if name.is_empty() {
            name = clean(&self.default);
        }
        format!("{}|{name}|{}", self.id, self.icon)
    }
}
struct Candidate {
    choice: Choice,
    category: usize,
    existing: bool,
    value: Option<f32>,
}
#[derive(Clone, Copy)]
enum Action {
    Search,
    Type,
    Group(usize),
    Pick(usize),
    Name,
    Image(usize),
    Sensor,
    Cancel,
    Accept,
}
struct Picker {
    live: Live,
    existing: Vec<String>,
    editing: bool,
    ty: usize,
    group: usize,
    query: String,
    pool: Vec<Candidate>,
    picks: Vec<Choice>,
    offset: f32,
    limit: f32,
    hits: Vec<(Rect, Action)>,
    output: Output,
}
impl Picker {
    fn new(live: Live, keys: &[String], edit: Option<usize>) -> Self {
        let mut existing = keys.to_owned();
        let mut picks = Vec::new();
        let mut ty = 0;
        if let Some(i) = edit {
            let key = existing.remove(i);
            ty = kind(&key);
            picks.push(Choice::from_key(&key));
        }
        let mut p = Self {
            live,
            existing,
            editing: edit.is_some(),
            ty,
            group: 0,
            query: String::new(),
            pool: vec![],
            picks,
            offset: 0.,
            limit: 0.,
            hits: vec![],
            output: Default::default(),
        };
        p.refresh();
        p
    }
    fn run(self, owner: HWND) -> Result<Option<Vec<String>>> {
        let output = self.output.clone();
        if self.editing {
            windows_ui::modal(owner, "编辑指标", 420., 330., self)?;
        } else {
            windows_ui::modal(owner, "添加传感器", 600., 600., self)?;
        }
        Ok(output.take())
    }
    fn select(&mut self, i: usize) {
        let item = &self.pool[i];
        if item.existing {
            return;
        }
        if let Some(index) = self.picks.iter().position(|c| c.id == item.choice.id) {
            self.picks.remove(index);
        } else {
            self.picks.push(item.choice.clone());
        }
    }
    fn visible(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        self.pool
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                kind(&item.choice.id) == self.ty
                    && (self.group == 0 || item.category == self.group)
                    && (q.is_empty()
                        || item
                            .choice
                            .id
                            .split('|')
                            .skip(1)
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_lowercase()
                            .contains(&q))
            })
            .map(|(i, _)| i)
            .collect()
    }
    fn type_label(&self, ty: usize) -> String {
        let count = self
            .pool
            .iter()
            .filter(|s| kind(&s.choice.id) == ty)
            .count();
        format!("{} ({count})", TYPE_LABELS[ty])
    }
    fn draw_list(&mut self, c: &Canvas, f: Frame) {
        let search = rect(16., 48., 390., 32.);
        ui::field(c, search, "", "", over(f, search));
        c.text("\u{e721}", rect(21., 48., 21., 32.), Icon, Center, t().soft);
        let empty = self.query.is_empty();
        c.text(
            if empty {
                "搜索传感器"
            } else {
                &self.query
            },
            rect(45., 48., 350., 32.),
            Label,
            Left,
            if empty { t().disabled } else { t().text },
        );
        let ty = rect(414., 48., 170., 32.);
        ui::field(c, ty, "", "", over(f, ty));
        c.text(
            &self.type_label(self.ty),
            rect(425., 48., 133., 32.),
            Label,
            Left,
            t().text,
        );
        c.symbol("ChevronDown", rect(562., 58., 12., 12.), t().soft);
        self.hits
            .extend([(search, Action::Search), (ty, Action::Type)]);
        let mut all = [0usize; 7];
        let mut available = [0usize; 7];
        for item in self.pool.iter().filter(|r| kind(&r.choice.id) == self.ty) {
            for i in [0, item.category] {
                all[i] += 1;
                if !item.existing {
                    available[i] += 1;
                }
            }
        }
        if all[self.group] == 0 {
            self.group = 0;
        }
        let hint = if self.live.borrow().loading {
            "正在加载传感器…".into()
        } else if all[0] == 0 {
            "未检测到此类传感器，请确认 OneBoxSvc 和硬件采集进程正在运行。".into()
        } else if available[0] == 0 {
            "此类型的传感器均已添加。".into()
        } else {
            format!(
                "按硬件分类排列，{} 个可添加，已添加的传感器会自动禁用。",
                available[0]
            )
        };
        c.text(&hint, rect(18., 84., 564., 24.), Small, Left, t().soft);
        let mut y = LIST_TOP;
        for (i, title) in std::iter::once("全部").chain(CATEGORIES).enumerate() {
            if i > 0 && all[i] == 0 {
                continue;
            }
            let r = rect(16., y, 132., 36.);
            let active = i == self.group;
            if active || over(f, r) {
                let fill = if active { t().selected } else { t().hover };
                c.fill(r, t().control_radius, fill);
            }
            if active {
                c.fill(rect(26., y + 15., 6., 6.), 3., t().primary);
            }
            c.text(
                title,
                rect(40., y, 76., 36.),
                if active { Heading } else { Label },
                Left,
                if active { t().text } else { t().soft },
            );
            c.text(
                &available[i].to_string(),
                rect(115., y, 23., 36.),
                Small,
                Right,
                t().soft,
            );
            self.hits.push((r, Action::Group(i)));
            y += 38.;
        }
        let visible = self.visible();
        let height = LIST_BOTTOM - LIST_TOP;
        let extent = visible.len() as f32 * ROW;
        self.limit = (extent - height).max(0.);
        self.offset = self.offset.min(self.limit);
        let list = rect(156., LIST_TOP, 428., height);
        ui::card(c, list);
        if visible.is_empty() {
            c.text(
                if all[0] == 0 {
                    "（无可用传感器）"
                } else {
                    "没有匹配的传感器"
                },
                rect(168., LIST_TOP + 4., 380., 40.),
                Label,
                Left,
                t().soft,
            );
        }
        c.clip(list, || {
            let mut y = LIST_TOP - self.offset;
            for i in visible {
                let r = rect(160., y, 416., ROW);
                y += ROW;
                if y <= LIST_TOP || r.top >= LIST_BOTTOM {
                    continue;
                }
                let item = &self.pool[i];
                let checked = self.picks.iter().any(|choice| choice.id == item.choice.id);
                let mid = r.top + ROW / 2.;
                if !item.existing {
                    let mut hit = r;
                    hit.top = hit.top.max(LIST_TOP);
                    hit.bottom = hit.bottom.min(LIST_BOTTOM);
                    self.hits.push((hit, Action::Pick(i)));
                    if over(f, r) || checked {
                        let fill = if checked { t().active } else { t().hover };
                        c.fill(r, t().control_radius, fill);
                    }
                    ui::checkbox(c, 168., mid, checked);
                } else {
                    c.symbol("Success", rect(168., mid - 8., 16., 16.), t().disabled);
                }
                let mut fields = item.choice.id.split('|').skip(1);
                let hardware = fields.next().unwrap_or_default();
                let sensor = fields.next().unwrap_or_default();
                let tint = if item.existing {
                    t().disabled
                } else {
                    t().text
                };
                c.text(
                    sensor,
                    rect(
                        194.,
                        r.top + 4.,
                        if item.existing { 225. } else { 292. },
                        20.,
                    ),
                    Label,
                    Left,
                    tint,
                );
                if item.existing {
                    c.text(
                        "已添加",
                        rect(420., r.top + 4., 60., 20.),
                        Small,
                        Right,
                        t().soft,
                    );
                }
                c.text(
                    hardware,
                    rect(194., r.top + 25., 292., 16.),
                    Small,
                    Left,
                    if item.existing {
                        t().disabled
                    } else {
                        t().soft
                    },
                );
                c.text(
                    &reading(item.value, self.ty),
                    rect(493., r.top, 74., ROW),
                    Label,
                    Right,
                    tint,
                );
            }
        });
        if self.limit > 0. {
            let scale = height / extent;
            c.fill(
                rect(578., LIST_TOP + self.offset * scale, 3., height * scale),
                1.5,
                t().disabled,
            );
        }
    }
    fn form(&mut self, c: &Canvas, f: Frame) {
        let choice = self.picks.last();
        let (name, x, y) = if self.editing {
            c.text("显示名称", rect(16., 44., 380., 22.), Small, Left, t().soft);
            c.text("图标", rect(16., 110., 380., 22.), Small, Left, t().soft);
            c.text("传感器", rect(16., 182., 380., 22.), Small, Left, t().soft);
            let r = rect(16., 206., 388., 32.);
            let id = &self.picks[0].id;
            let available = self.pool.iter().any(|s| history::matches(id, &s.choice.id));
            let title = if available {
                source(id)
            } else {
                format!("当前暂不可用 — {}", source(id))
            };
            c.fill(r, t().control_radius, t().raised);
            c.text(&title, rect(24., 206., 348., 32.), Label, Left, t().text);
            c.symbol("ChevronDown", rect(382., 216., 12., 12.), t().soft);
            self.hits.push((r, Action::Sensor));
            (rect(16., 68., 388., 32.), 16., 136.)
        } else {
            ui::card(c, rect(16., 426., 568., 110.));
            let title = choice.map_or_else(
                || "勾选传感器后可修改显示名称和图标".into(),
                |s| format!("编辑 · {}", source(&s.id)),
            );
            c.text(&title, rect(28., 432., 544., 25.), Label, Left, t().soft);
            (rect(28., 459., 544., 30.), 28., 496.)
        };
        ui::field(c, name, choice.map_or("", |p| &p.name), "", over(f, name));
        if choice.is_some() {
            self.hits.push((name, Action::Name));
        }
        for (i, (id, symbol)) in ICONS.iter().enumerate() {
            let x = x + i as f32 * 39.;
            let area = rect(x, y, 34., 32.);
            let active = choice.is_some_and(|v| v.icon == *id);
            if active || over(f, area) {
                let fill = if active { t().outline } else { t().raised };
                c.fill(area, t().control_radius, fill);
            }
            c.symbol(
                symbol,
                rect(x + 8., y + 7., 18., 18.),
                if active {
                    t().text
                } else if choice.is_some() {
                    t().soft
                } else {
                    t().disabled
                },
            );
            if choice.is_some() {
                self.hits.push((area, Action::Image(i)));
            }
        }
        let top = f.height - 48.;
        let cancel = rect(f.width - 192., top, 80., 32.);
        let save = rect(f.width - 104., top, 88., 32.);
        f.button(c, cancel, "取消", false);
        self.hits.push((cancel, Action::Cancel));
        if !self.editing {
            c.text(
                &format!("已选 {} 项", self.picks.len()),
                rect(16., top, 212., 32.),
                Label,
                Left,
                t().soft,
            );
        }
        if choice.is_some() {
            f.button(
                c,
                save,
                if self.editing {
                    "保存"
                } else {
                    "确认添加"
                },
                true,
            );
            self.hits.push((save, Action::Accept));
        } else {
            c.fill(save, t().button_radius, t().raised);
            c.text("确认添加", save, Label, Center, t().disabled);
        }
    }
}

impl Content for Picker {
    fn refresh_ms(&self) -> u32 {
        500
    }
    fn refresh(&mut self) {
        let mut state = self.live.borrow_mut();
        state.refresh();
        let Some(snap) = &state.snapshot else {
            for item in &mut self.pool {
                item.value = None;
            }
            return;
        };
        let mut seen = HashSet::new();
        let enabled: HashSet<_> = self
            .existing
            .iter()
            .filter_map(|key| resolve_id(key, &snap.sensors))
            .collect();
        self.pool = snap
            .sensors
            .iter()
            .filter(|s| {
                TYPES.contains(&s.sensor_type.as_str()) && seen.insert(sensor_key(s).to_lowercase())
            })
            .map(|s| {
                let choice = Choice::from_sensor(s, snap);
                let value = history::resolve(&choice.id, snap).and_then(|m| m.value);
                let existing = enabled.contains(&choice.id);
                Candidate {
                    choice,
                    value,
                    existing,
                    category: category(&s.hardware_type, "") + 1,
                }
            })
            .collect();
        self.pool
            .sort_by(|a, b| (a.category, &a.choice.id).cmp(&(b.category, &b.choice.id)));
    }
    fn draw(&mut self, c: &Canvas, f: Frame) {
        self.hits.clear();
        if self.editing {
            f.header(c, "Edit", "编辑指标");
        } else {
            f.header(c, "Add", "添加传感器");
            self.draw_list(c, f);
        }
        self.form(c, f);
    }
    fn scroll(&mut self, f: Frame, dir: f32, _: bool, _: bool) {
        if (LIST_TOP..LIST_BOTTOM).contains(&f.y) {
            self.offset = (self.offset - dir * ROW * 2.).clamp(0., self.limit);
        }
    }
    fn click(&mut self, f: Frame) -> Result<()> {
        let Some((area, action)) = self.hits.iter().find(|(r, _)| over(f, *r)).copied() else {
            return Ok(());
        };
        match action {
            Action::Cancel => windows_ui::close(f.hwnd),
            Action::Accept => {
                self.output
                    .replace(Some(self.picks.iter().map(Choice::encode).collect()));
                windows_ui::close(f.hwnd);
            }
            Action::Name => {
                if let Some(pick) = self.picks.last_mut()
                    && let Some(name) = input::edit(f, area, &pick.name, false, false)?
                {
                    pick.name = name;
                }
            }
            Action::Image(i) => {
                if let Some(pick) = self.picks.last_mut() {
                    pick.icon = ICONS[i].0.into();
                }
            }
            Action::Search => {
                let original = self.query.clone();
                let bounds = desktop::bounds(f.hwnd);
                let size = SIZE {
                    cx: bounds.right - bounds.left,
                    cy: bounds.bottom - bounds.top,
                };
                let mut canvas = Canvas::new(size)?;
                let result = input::search(f, area, &original, |query| {
                    self.query = query.into();
                    self.offset = 0.;
                    if canvas.begin(size, size.cx as f32 / f.width).is_ok() {
                        self.draw(&canvas, f);
                        let _ = canvas.present(
                            f.hwnd,
                            POINT {
                                x: bounds.left,
                                y: bounds.top,
                            },
                        );
                    }
                })?;
                self.query = result.unwrap_or(original);
            }
            Action::Type => {
                let mut menu = Popup::new()?;
                for i in 0..TYPES.len() {
                    menu.item(&self.type_label(i), i == self.ty, i)?;
                }
                if let Some(i) = menu.pick(f.hwnd) {
                    self.ty = i;
                    self.offset = 0.;
                }
            }
            Action::Sensor => {
                let mut menu = Popup::new()?;
                let current = &self.picks[0].id;
                if !self
                    .pool
                    .iter()
                    .any(|s| history::matches(current, &s.choice.id))
                {
                    menu.item(
                        &format!("当前暂不可用 — {}", source(current)),
                        true,
                        current.clone(),
                    )?;
                }
                for item in self
                    .pool
                    .iter()
                    .filter(|s| kind(&s.choice.id) == self.ty && !s.existing)
                {
                    let id = &item.choice.id;
                    menu.item(&source(id), history::matches(current, id), id.clone())?;
                }
                if let Some(id) = menu.pick(f.hwnd) {
                    self.picks[0].id = id;
                }
            }
            Action::Group(i) => {
                self.group = i;
                self.offset = 0.;
            }
            Action::Pick(i) => self.select(i),
        }
        Ok(())
    }
}
pub(super) fn add(owner: HWND, live: Live, keys: &[String]) -> Result<Option<Vec<String>>> {
    Picker::new(live, keys, None).run(owner)
}
pub(super) fn edit(
    owner: HWND,
    live: Live,
    keys: &[String],
    index: usize,
) -> Result<Option<String>> {
    Ok(Picker::new(live, keys, Some(index))
        .run(owner)?
        .and_then(|mut list| list.pop()))
}
pub(super) fn preview(dir: &std::path::Path, ui: &Settings) -> Result<()> {
    let mut keys = metrics(ui.read(METRICS));
    let mut picker = Picker::new(ui.live.clone(), &keys, None);
    if let Some(i) = picker
        .visible()
        .into_iter()
        .find(|&i| !picker.pool[i].existing)
    {
        picker.select(i);
    }
    windows_ui::preview(&dir.join("settings-picker.bmp"), 600, 600, picker)?;
    if keys.is_empty() {
        keys.push("Temperature|CPU|CPU Package|CPU|cpu".into());
    }
    windows_ui::preview(
        &dir.join("settings-metric.bmp"),
        420,
        330,
        Picker::new(ui.live.clone(), &keys, Some(0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sensor(ty: &str, hw: &str, name: &str) -> Sensor {
        Sensor {
            hardware_type: if hw == "Ryzen" { "Cpu" } else { "GpuNvidia" }.into(),
            hardware_name: hw.into(),
            sensor_type: ty.into(),
            sensor_name: name.into(),
        }
    }
    #[test]
    fn selections_survive_search_type_changes_refresh_and_name_edits() {
        let snap = Snapshot {
            sensors: vec![
                sensor("Temperature", "Ryzen", "Core"),
                sensor("Temperature", "RTX", "GPU"),
                sensor("Fan", "RTX", "Fan 1"),
                sensor("Fan", "RTX", "Fan 1"),
            ],
            ..Default::default()
        };
        let live = Live::default();
        live.borrow_mut().snapshot = Some(snap);
        let mut p = Picker::new(live, &["Temperature|Ryzen|Core|CPU|cpu".into()], None);
        assert_eq!(p.visible().len(), 2);
        p.select(0);
        assert!(p.picks.is_empty());
        p.query = "rTx".into();
        assert_eq!(p.visible().len(), 1);
        p.select(p.visible()[0]);
        p.picks[0].name = "  显卡|温度, 1;2 ".into();
        p.ty = 1;
        p.group = 2;
        p.refresh();
        assert_eq!(p.visible().len(), 1);
        let fan = p.visible()[0];
        p.select(fan);
        assert_eq!(p.picks.len(), 2);
        assert_eq!(
            p.picks[0].encode(),
            "Temperature|RTX|GPU|显卡 温度， 1；2|gpu"
        );
        p.select(fan);
        assert_eq!(p.picks.len(), 1);
        p.query = "missing".into();
        assert!(p.visible().is_empty());
    }
    #[test]
    fn remap_requires_a_unique_sensor_of_the_same_type() {
        let key = "Temperature|Old|Core|CPU|cpu";
        let mut sensors = vec![
            sensor("Fan", "RTX", "Core"),
            sensor("Temperature", "Ryzen", "Core"),
        ];
        assert_eq!(resolve_id(key, &sensors).unwrap(), "Temperature|Ryzen|Core");
        sensors.push(sensor("Temperature", "RTX", "Core"));
        assert!(resolve_id(key, &sensors).is_none());
        assert_eq!(
            resolve_id("Temperature|Ryzen|Core", &sensors).unwrap(),
            "Temperature|Ryzen|Core"
        );
    }
}

//! The settings window is data: a page is a list of sections and a section is
//! a list of rows. To add or move an option, edit one line in `content.rs`.
use crate::ui::Tone;

/// One sidebar entry. Its index in `PAGES` is the public tab number.
pub(super) struct Page {
    pub title: &'static str,
    pub icon: &'static str,
    pub group: &'static str,
}
const fn entry(group: &'static str, title: &'static str, icon: &'static str) -> Page {
    Page { title, icon, group }
}
pub(super) const PAGES: [Page; 9] = [
    entry("基础", "常规", "Settings"),
    entry("基础", "板块", "Modules"),
    entry("工具", "内存", "MemoryClean"),
    entry("工具", "翻译", "Translate"),
    entry("工具", "截图", "Capture"),
    entry("工具", "剪贴板", "Clipboard"),
    entry("工具", "性能", "Performance"),
    entry("工具", "OneMic", "OneMic"),
    entry("系统", "关于", "Brand"),
];

/// Which control a row shows and how its value is validated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Toggle,
    Integer(u32, u32, &'static str),
    Scale,
    Font,
    Text,
    Paragraph,
    Secret,
    Path,
    Shortcut,
    Corner,
    Theme,
    /// A card of the floating window at this position of the order. The flag
    /// tells whether it has a visibility switch.
    Module(usize, bool),
    ReadOnly,
    ClearHistory,
    PreviewToast,
    CheckUpdate,
    Link(&'static str),
}

pub(super) struct Row {
    pub label: String,
    pub detail: &'static str,
    pub key: String,
    pub kind: Kind,
    pub default: String,
    pub icon: &'static str,
    pub tag: Option<(&'static str, Tone)>,
    /// The row is dimmed and inert until this switch is on.
    pub parent: &'static str,
}
impl Row {
    pub fn new(label: &str, key: &str, kind: Kind, default: impl ToString) -> Self {
        Self {
            label: label.into(),
            detail: "",
            key: key.into(),
            kind,
            default: default.to_string(),
            icon: "",
            tag: None,
            parent: "",
        }
    }
    pub fn detail(mut self, detail: &'static str) -> Self {
        self.detail = detail;
        self
    }
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = icon;
        self
    }
    pub fn tag(mut self, label: &'static str, tone: Tone) -> Self {
        self.tag = Some((label, tone));
        self
    }
    pub fn needs(mut self, key: &'static str) -> Self {
        self.parent = key;
        self
    }
}
pub(super) fn toggle(label: &str, key: &str, default: bool) -> Row {
    Row::new(label, key, Kind::Toggle, default as u8)
}
pub(super) fn shortcut(label: &str, key: &str) -> Row {
    Row::new(label, key, Kind::Shortcut, 0)
}
pub(super) fn number(
    label: &str,
    key: &str,
    range: (u32, u32),
    suffix: &'static str,
    default: u32,
) -> Row {
    Row::new(label, key, Kind::Integer(range.0, range.1, suffix), default)
}

pub(super) struct Section {
    pub caption: &'static str,
    pub footnote: &'static str,
    pub rows: Vec<Row>,
}
pub(super) fn section(caption: &'static str, rows: Vec<Row>) -> Section {
    Section {
        caption,
        footnote: "",
        rows,
    }
}
impl Section {
    pub fn footnote(mut self, text: &'static str) -> Self {
        self.footnote = text;
        self
    }
}

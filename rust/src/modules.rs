//! The floating window is a list of independent modules. This registry is the
//! only place that knows which ones exist; order and visibility are data.
//! To add a module: add an entry here and a widget in `view/`.

pub const ORDER_PREF: &str = "UI.ModuleOrder";

/// Where a module lives on the floating window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A card of its own, which can be reordered.
    Card,
    /// A shortcut inside the shared "快捷操作" row.
    Shortcut,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Module {
    /// Stable key. `UI.Show{id}` stores visibility and the id stores order.
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub icon: &'static str,
    pub place: Place,
}

/// Holds the row of `Place::Shortcut` modules. It has no visibility switch of
/// its own: it disappears when every shortcut is off.
pub const TOOLS: &str = "Tools";

pub const MODULES: [Module; 10] = [
    Module {
        id: "Temp",
        name: "硬件监控",
        summary: "温度、风扇转速和近期曲线",
        icon: "Temperature",
        place: Place::Card,
    },
    Module {
        id: "Power",
        name: "电源计划",
        summary: "切换 Windows 电源方案",
        icon: "Power",
        place: Place::Card,
    },
    Module {
        id: "Audio",
        name: "音频输出",
        summary: "切换输出设备、调节音量",
        icon: "Audio",
        place: Place::Card,
    },
    Module {
        id: "OneMic",
        name: "OneMic",
        summary: "降噪、共享和音效快捷按钮",
        icon: "OneMic",
        place: Place::Card,
    },
    Module {
        id: "Mem",
        name: "内存清理",
        summary: "占用、缓存和一键清理",
        icon: "MemoryClean",
        place: Place::Card,
    },
    Module {
        id: TOOLS,
        name: "快捷操作",
        summary: "翻译、趋势、剪贴板和截图入口",
        icon: "Modules",
        place: Place::Card,
    },
    Module {
        id: "Launcher",
        name: "快捷启动",
        summary: "八格程序、文件夹和网址",
        icon: "Launcher",
        place: Place::Card,
    },
    Module {
        id: "Translate",
        name: "翻译",
        summary: "文本翻译和框选图片翻译",
        icon: "Translate",
        place: Place::Shortcut,
    },
    Module {
        id: "Clipboard",
        name: "剪贴板历史",
        summary: "最近复制的文本和图片",
        icon: "Clipboard",
        place: Place::Shortcut,
    },
    Module {
        id: "Gallery",
        name: "截图文件夹",
        summary: "打开截图保存位置",
        icon: "Gallery",
        place: Place::Shortcut,
    },
];

pub fn find(id: &str) -> Option<&'static Module> {
    MODULES.iter().find(|m| m.id == id)
}

/// The registry key that stores whether a module is shown.
pub fn pref(id: &str) -> String {
    format!("UI.Show{id}")
}

pub fn cards() -> impl Iterator<Item = &'static Module> {
    MODULES.iter().filter(|m| m.place == Place::Card)
}
pub fn shortcuts() -> impl Iterator<Item = &'static Module> {
    MODULES.iter().filter(|m| m.place == Place::Shortcut)
}

/// Turn the saved order into a complete list of card ids. Unknown and repeated
/// ids are dropped. Cards missing from an older setting keep their default
/// neighbour, so an update never hides a new module.
pub fn parse(saved: Option<&str>) -> Vec<&'static str> {
    let mut order: Vec<&'static str> = Vec::new();
    for id in saved.unwrap_or_default().split(',').map(str::trim) {
        if let Some(module) = find(id)
            && module.place == Place::Card
            && !order.contains(&module.id)
        {
            order.push(module.id);
        }
    }
    let mut previous: Option<&'static str> = None;
    for module in cards() {
        if !order.contains(&module.id) {
            let at = previous
                .and_then(|id| order.iter().position(|o| *o == id))
                .map_or(0, |i| i + 1);
            order.insert(at, module.id);
        }
        previous = Some(module.id);
    }
    order
}
pub fn format_order(order: &[&str]) -> String {
    order.join(",")
}

/// Move one card to a new position and return the new order.
pub fn moved(order: &[&'static str], from: usize, to: usize) -> Vec<&'static str> {
    let mut next = order.to_vec();
    if from < next.len() {
        let id = next.remove(from);
        next.insert(to.min(next.len()), id);
    }
    next
}

/// Order saved by the user, or the default order.
pub fn order() -> Vec<&'static str> {
    parse(crate::prefs::get(ORDER_PREF).as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    const DEFAULT: [&str; 7] = [
        "Temp", "Power", "Audio", "OneMic", "Mem", "Tools", "Launcher",
    ];

    #[test]
    fn missing_order_uses_the_registry_order() {
        assert_eq!(parse(None), DEFAULT);
        assert_eq!(parse(Some("")), DEFAULT);
    }
    #[test]
    fn unknown_repeated_and_shortcut_ids_are_ignored() {
        let order = parse(Some("Mem, Nope ,Mem,Translate,Temp"));
        assert_eq!(order.len(), DEFAULT.len());
        assert!(order.iter().position(|i| *i == "Mem") < order.iter().position(|i| *i == "Temp"));
        assert!(!order.contains(&"Translate"));
    }
    #[test]
    fn a_new_module_appears_after_its_default_neighbour() {
        // Saved before "Tools" existed.
        let order = parse(Some("Launcher,Mem,OneMic,Audio,Power,Temp"));
        let mem = order.iter().position(|i| *i == "Mem").unwrap();
        assert_eq!(order[mem + 1], "Tools");
    }
    #[test]
    fn moving_is_clamped_and_round_trips() {
        let order = parse(None);
        let next = moved(&order, 0, 99);
        assert_eq!(next.last(), Some(&"Temp"));
        assert_eq!(parse(Some(&format_order(&next))), next);
        assert_eq!(moved(&order, 99, 0), order);
        assert_eq!(moved(&moved(&order, 1, 4), 4, 1), order);
    }
    #[test]
    fn ids_are_unique_and_have_icons() {
        let icons = include_str!("../assets/icons.txt");
        for (i, m) in MODULES.iter().enumerate() {
            assert!(MODULES[i + 1..].iter().all(|o| o.id != m.id));
            assert!(
                icons
                    .lines()
                    .any(|l| l.split_once(' ').is_some_and(|(n, _)| n == m.icon)),
                "{}",
                m.icon
            );
        }
    }
}

//! What each page contains. `render.rs` draws any of it.
use super::{
    STUDIO,
    schema::{Kind, Row, Section, number, section, shortcut, toggle},
};
use crate::{machine, modules, prefs, theme, ui::Tone};

/// `order` is the saved card order; only the 板块 page depends on it.
pub(super) fn page(tab: usize, order: &[&'static str]) -> Vec<Section> {
    match tab {
        0 => general(),
        1 => module_list(order),
        2 => memory(),
        3 => translation(),
        4 => screenshot(),
        5 => clipboard(),
        6 => performance(),
        7 => studio(),
        _ => about(),
    }
}
fn general() -> Vec<Section> {
    vec![
        section(
            "外观",
            vec![
                Row::new("主题", theme::PREF, Kind::Theme, theme::CHOICES[0].0),
                Row::new(
                    "界面字体",
                    "App.FontFamily",
                    Kind::Font,
                    "Microsoft YaHei UI",
                )
                .detail("OneBox 预览 1234"),
                Row::new("界面缩放", "WindowScale.Factor", Kind::Scale, "0"),
            ],
        ),
        section(
            "窗口",
            vec![
                toggle("窗口置顶", "Topmost", false),
                toggle("锁定位置", "LockPosition", false).detail("锁定后切换分辨率也不会移动窗口"),
            ],
        ),
        section(
            "自动折叠",
            vec![
                toggle("启用自动折叠", "AutoCollapse", true),
                number("鼠标离开后折叠", "AutoCollapseDelay", (0, 86400), "秒", 8)
                    .detail("0 表示立即折叠"),
                toggle("手动折叠后仍允许悬停展开", "AutoExpandAfterManual", false),
            ],
        ),
        section(
            "启动",
            vec![toggle("开机自启", "AutoStart.Enabled", prefs::starts())],
        ),
    ]
}
fn module_list(order: &[&'static str]) -> Vec<Section> {
    let cards = order.iter().filter_map(|id| modules::find(id));
    vec![
        section(
            "悬浮窗板块",
            cards
                .enumerate()
                .map(|(i, m)| {
                    let kind = Kind::Module(i, m.id != modules::TOOLS);
                    Row::new(m.name, &modules::pref(m.id), kind, 1)
                        .detail(m.summary)
                        .icon(m.icon)
                })
                .collect(),
        )
        .footnote("用箭头调整显示顺序。关闭板块会同时停用对应的后台功能和快捷键。"),
        section(
            "快捷操作",
            modules::shortcuts()
                .map(|m| {
                    toggle(m.name, &modules::pref(m.id), true)
                        .detail(m.summary)
                        .icon(m.icon)
                })
                .collect(),
        )
        .footnote("「截图文件夹」只控制入口，截图功能在「截图」页设置。"),
        section(
            "快捷键",
            vec![
                shortcut("循环切换音频输出", "Audio.CycleHotkey"),
                shortcut("循环切换电源计划", "Power.CycleHotkey"),
            ],
        ),
    ]
}
fn memory() -> Vec<Section> {
    const TIPS: [&str; machine::CLEAN_AREAS.len()] = [
        "释放各进程的工作集（已加载到物理内存的代码与数据），把未使用的页面交还系统。",
        "归还系统文件缓存：Windows 用来加速文件读取的内存被释放回可用池。",
        "只清理低优先级的 standby 页（影响小、释放慢但稳定）。",
        "清空整个 standby（备用）列表，包括所有优先级缓存的页面。",
        "把已修改但尚未写回磁盘的脏页刷盘后转入可用列表。",
        "Windows 8.1 及以上：归还注册表配置单元的缓存内存。",
        "Windows 10 及以上：合并相同内容的物理内存页（内存压缩 / 共享）。",
    ];
    let areas = machine::CLEAN_AREAS.iter().zip(TIPS);
    vec![
        section(
            "自动清理",
            vec![
                toggle("启用自动清理", "AutoCleanEnabled", false),
                toggle("按内存占用率清理", "AutoCleanByThreshold", true),
                number("占用率达到", "AutoCleanThreshold", (1, 100), "%", 80)
                    .needs("AutoCleanByThreshold"),
                toggle("定时清理", "AutoCleanByTime", true),
                number("清理间隔", "AutoCleanMinutes", (1, 525600), "分钟", 30)
                    .needs("AutoCleanByTime"),
                toggle("自动清理时允许危险项", "AutoCleanAllowFreezes", false)
                    .detail("关闭时，自动清理会跳过下方标了「可能卡顿」的区域")
                    .tag("可能卡顿", Tone::Warn),
            ],
        ),
        section(
            "要清理的内存区域",
            areas
                .map(|(&(key, name, flag), tip)| {
                    let row = toggle(name, key, flag & machine::DISRUPTIVE == 0).detail(tip);
                    if machine::disruptive_option(key) {
                        row.tag("可能卡顿", Tone::Warn)
                    } else {
                        row
                    }
                })
                .collect(),
        ),
    ]
}
fn translation() -> Vec<Section> {
    vec![
        section(
            "百度大模型翻译 API",
            vec![
                Row::new("API Key", "Translate.Key", Kind::Secret, "").tag("必填", Tone::Danger),
                Row::new("APPID（可选）", "Translate.AppId", Kind::Text, ""),
                Row::new(
                    "翻译指令（可选）",
                    "Translate.Instruction",
                    Kind::Paragraph,
                    "",
                ),
            ],
        ),
        section(
            "快捷键",
            vec![
                Row::new("翻译剪贴板文本", "", Kind::ReadOnly, "Ctrl+Shift+T")
                    .detail("全局快捷键，固定"),
                shortcut("框选图片翻译", "Screenshot.ImageTranslateHotkey"),
            ],
        ),
    ]
}
fn screenshot() -> Vec<Section> {
    const GAME: &str = "Screenshot.GameBarEnabled";
    vec![
        section(
            "基本",
            vec![
                shortcut("截图快捷键", "Screenshot.Hotkey"),
                Row::new("保存位置", "Screenshot.RootDir", Kind::Path, ""),
            ],
        ),
        section(
            "截图通知",
            vec![
                Row::new("弹出位置", "Screenshot.ToastPosition", Kind::Corner, 0)
                    .detail("显示在截图时前台应用所在屏幕，悬停时暂停关闭"),
                number(
                    "显示时间",
                    "Screenshot.ToastDurationSeconds",
                    (1, 30),
                    "秒",
                    5,
                ),
                toggle("缩略版通知", "Screenshot.ToastCompact", false)
                    .detail("小缩略图，更少占屏"),
                toggle(
                    "避免通知被再次截图截入",
                    "Screenshot.ToastExcludeFromCapture",
                    true,
                )
                .detail("启用系统截图排除，OneBox 再次截图前会关闭旧通知。部分游戏或第三方截图工具可能不支持排除。"),
                Row::new("查看通知效果", "", Kind::PreviewToast, "预览通知"),
            ],
        ),
        section(
            "Game Bar 截图回退",
            vec![
                toggle("启用 Game Bar 截图回退", GAME, false).detail("用于 HDR 和全屏游戏"),
                Row::new("截图读取位置", "Screenshot.GameBarDir", Kind::Path, "").needs(GAME),
                shortcut("Game Bar 截图快捷键", "Screenshot.GameBarHotkey")
                    .detail("需与 Game Bar 使用相同快捷键，建议选择不含 Win 的组合。")
                    .needs(GAME),
            ],
        ),
        section(
            "外部截图接管",
            vec![
                toggle(
                    "启用外部截图接管（不模拟按键）",
                    "Screenshot.ExternalTakeoverEnabled",
                    false,
                )
                .detail("在游戏中按 Game Bar、Steam 或显卡工具的实体截图键，OneBox 会监听新图片、复制归档并弹出提示。支持子目录。"),
                Row::new(
                    "官方截图保存目录",
                    "Screenshot.ExternalTakeoverDir",
                    Kind::Path,
                    "",
                ),
            ],
        )
        .footnote("适合有反作弊的游戏。启用前请先选择实际的截图目录。"),
    ]
}
fn clipboard() -> Vec<Section> {
    vec![section(
        "",
        vec![
            shortcut("打开剪贴板历史", "Clipboard.Hotkey"),
            Row::new("保留最近 20 条", "", Kind::ClearHistory, "清空历史")
                .detail("文本和图片都在本机加密保存"),
        ],
    )]
}
fn performance() -> Vec<Section> {
    const MAX: u32 = i32::MAX as u32;
    vec![section(
        "",
        vec![
            number("刷新间隔", "Temp.IntervalMs", (500, 60000), "ms", 1000),
            number("高温警告", "Temp.WarnC", (1, MAX), "°C", 80),
            number("超高温", "Temp.CriticalC", (1, MAX), "°C", 95),
        ],
    )]
}
fn studio() -> Vec<Section> {
    vec![
        section(
            "",
            vec![
                toggle("OneBox 启动后自动共享", STUDIO, false)
                    .detail("悬浮窗的 OneMic 图标可打开音频工作台"),
            ],
        ),
        section(
            "全局快捷键",
            vec![
                shortcut("切换降噪", "AudioStudio.Hotkey.Denoise"),
                shortcut("切换均衡器", "AudioStudio.Hotkey.Eq"),
                shortcut("切换 BGM", "AudioStudio.Hotkey.Music"),
                shortcut("炸麦音效", "AudioStudio.Hotkey.Explode"),
                shortcut("切换监听", "AudioStudio.Hotkey.Monitor"),
            ],
        )
        .footnote("音效板每条音效的快捷键在 OneMic 窗口里设置，Ctrl+Shift+0 停止音效。"),
    ]
}
fn about() -> Vec<Section> {
    const HOME: Kind = Kind::Link("https://github.com/OneT1er/OneBox");
    vec![section(
        "",
        vec![
            Row::new("软件更新", "", Kind::CheckUpdate, "检查更新"),
            Row::new("项目主页", "", HOME, "GitHub 主页"),
        ],
    )]
}

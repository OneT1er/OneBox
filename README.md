<h1 align="center">OneBox</h1>

<p align="center">
  <strong>一个能折叠到桌面边缘的 Windows 工具箱</strong><br>
  看温度、换耳机、切电源计划，或用 OneMic 把音乐送进语音通话。
</p>

<p align="center">
  <a href="https://github.com/OneT1er/OneBox/releases/latest"><img src="https://img.shields.io/github/v/release/OneT1er/OneBox?color=8E8CD8&label=release" alt="最新版本"></a>
  <a href="https://github.com/OneT1er/OneBox/actions/workflows/release.yml"><img src="https://github.com/OneT1er/OneBox/actions/workflows/release.yml/badge.svg?branch=main" alt="Windows 构建状态"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-258FFA?logo=windows11&logoColor=white" alt="Windows 10 / 11 x64">
  <img src="https://img.shields.io/badge/Rust-2024-453449?logo=rust" alt="Rust 2024">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/OneT1er/OneBox?color=8E8CD8" alt="MIT"></a>
</p>

<p align="center">
  <a href="https://github.com/OneT1er/OneBox/releases/latest/download/OneBox-win-Setup.exe"><strong>下载安装版</strong></a>
  · <a href="https://github.com/OneT1er/OneBox/releases/latest/download/OneBox-win-Portable.zip">下载便携版</a>
  · <a href="#安装与使用">安装说明</a>
  · <a href="#开发与构建">本地构建</a>
  · <a href="CHANGELOG.md#v210-2026-12-26">v2.1.0 更新日志</a>
</p>

**v2.1.0** 新增「跟随系统」「浅色」「深色」三种主题，默认仍为「紫影」。右键点击悬浮窗板块即可调整顺序或隐藏板块。设置更改即时生效，托盘图标意外丢失后会自动恢复。

2.0 系列用 Rust 重写了悬浮窗、托盘、设置、OneMic、Windows 服务和硬件采集进程。界面延续紫影主题和原有的九个设置分页，沿用 1.x 的用户配置和历史记录。自 2.0.1 起，更新检查使用 GitHub 正式版直链，避免匿名 API 限流导致更新失败。

## 界面预览

<p align="center">
  <a href="assets/screenshots/panel.png"><img src="assets/screenshots/panel.png" width="280" alt="OneBox 悬浮窗，包含温度曲线、电源计划、音频设备、内存和快捷启动栏"></a>
  &nbsp;
  <a href="assets/screenshots/performance.png"><img src="assets/screenshots/performance.png" width="498" alt="性能设置按硬件分组，支持设置刷新间隔、阈值、筛选和置顶"></a>
</p>

截图由 v2.1.0 的 Windows 界面直接渲染，设备名、传感器数据、音频电平和启动项使用示例。点击图片可查看原图。

## 安装与使用

| 版本 | 如何启动 | 如何更新 |
| --- | --- | --- |
| 安装版 | 运行 `OneBox-win-Setup.exe`，按提示安装依赖 | 在「设置 → 关于」检查更新 |
| 便携版 | 完整解压 `OneBox-win-Portable.zip`，运行顶层的 `OneBox.exe` | 退出程序后下载并解压新版 |

如果 1.x 或 2.0.0 提示「无法连接 GitHub 更新源」，可能是当前网络的匿名 API 配额用完了。可以稍后重试，也可以直接[下载最新版安装包](https://github.com/OneT1er/OneBox/releases/latest/download/OneBox-win-Setup.exe)，退出旧版后运行，无需先卸载。

- 支持 Windows 10 / 11 x64。硬件采集通过 LibreHardwareMonitor 调用 .NET 10，便携版用户可自行安装 [.NET 10 桌面运行时 x64](https://dotnet.microsoft.com/download/dotnet/10.0)。
- 从 1.x 升级时保留已有的 OneBoxSvc。未安装服务时，OneBox 以当前用户权限读取可用传感器，部分温度和特权内存清理功能不可用。
- 如果当前安装目录的 OneBoxSvc 已停止，启动安装版时会尝试恢复它。需要管理员权限时 Windows 会请求确认。已禁用的服务不会被重新启用，便携版也不会启动或安装服务。
- 使用过独立 Rust 预览版的用户，请先从托盘退出旧版本。预览版与正式版共用配置和单实例锁，安装目录独立。
- 第一次使用时，右键点击托盘图标打开「设置 → 板块」，选择希望显示的功能。关闭板块也会停用对应的后台功能和快捷键。「截图文件夹」仅控制入口。
- 如需核对下载文件，请在 [Releases](https://github.com/OneT1er/OneBox/releases/latest) 下载 `SHA256SUMS.txt`，与 PowerShell 命令 `Get-FileHash .\OneBox-win-Setup.exe` 返回的 SHA-256 比对。

## 功能概览

### 悬浮窗与快捷操作

将窗口拖到常用位置。鼠标离开后它会按设定的延时折叠，悬停时展开。可以设置窗口置顶、锁定位置、缩放、字体和手动折叠后的行为。

| 想做什么 | 操作 |
| --- | --- |
| 切换输出设备或电源计划 | 点击相应选项，可在「设置 → 板块」绑定循环切换快捷键 |
| 为耳机或音箱单独设快捷键 | 右键点击音频设备，可录入、修改或清除快捷键 |
| 调音量或静音 | 在悬浮窗内滚动滚轮、拖动滑块，或点击扬声器图标 |
| 切换主题 | 打开「设置 → 常规 → 外观」，或在托盘右键菜单中选择「主题」 |
| 调整板块 | 右键点击板块，选择「上移」「下移」或「隐藏此板块」。在「设置 → 板块」中恢复显示 |
| 查看传感器 | 右键点击硬件监控区，选择「监控设置」，或打开「设置 → 性能」 |
| 查看剪贴板 | 点击「剪贴板」，或在「设置 → 剪贴板」绑定快捷键 |
| 翻译剪贴板文本 | 按 `Ctrl+Shift+T` |
| 打开程序、文件夹或网站 | 拖入快捷启动栏，最多 8 项。网站会显示并缓存站点图标 |
| 操作托盘图标 | 左键显示窗口，右键打开菜单，中键清理内存 |

<details>
<summary>查看托盘右键菜单</summary>

![托盘右键菜单，显示内存占用、电源计划和三个常用开关](assets/screenshots/tray-menu.png)

</details>

内存卡片显示当前用量和缓存。可以按时间间隔或占用率自动清理。在「设置 → 内存」或内存卡片右键菜单中启用可能卡顿的项目时，OneBox 会提示确认。手动清理直接按已保存的范围执行。自动清理默认跳过这些项目。旧版的两个刷写选项已合并为「已修改页列表」，原先勾选任一项都会保留选择。

### 性能趋势

在「设置 → 性能」搜索并批量添加传感器，按温度、风扇转速或控制量筛选。图钉决定悬浮窗精简态显示哪些指标，更多菜单可修改名称、图标、顺序和传感器绑定。

![性能趋势图，左轴显示温度，右轴显示风扇转速](assets/screenshots/chart.png)

点击「趋势」对照温度、风扇转速和前台应用时间段。先选择 5 分钟至全天的时间范围，再把鼠标移到想看的时间点，向上滚动放大，向下滚动缩小。放大后，在图中按住鼠标左键，向右拖看更早的数据，向左拖看更晚的数据。松开后画面停在当前时段，后台继续采集。缩回原范围、点击「恢复实时」或选择任一时间范围即可恢复实时刷新。

关闭图表后仍会在后台采集，遇到重启或读数缺失时曲线会断开。历史数据每 60 秒保存一次，正常退出时也会保存。

### OneMic

![OneMic 工作台，包含输入输出电平、麦克风、降噪、音乐共享和音效板](assets/screenshots/onemic.png)

1. 从 [VB-Audio 官方网站](https://vb-audio.com/Cable/) 安装 VB-CABLE，按驱动程序提示重启。
2. 打开 OneMic，选择实体麦克风和 `CABLE Input`，点击「开始共享」。
3. 将通话软件的麦克风设为 `CABLE Output`。需要分享音乐时，先播放音乐，再选择播放器进程。
4. 关闭工作台后共享会继续。结束时点击「停止共享」，并在通话软件中切回实体麦克风。

支持 Eco（RNNoise）、Balanced（GTCRN）、Quality（DeepFilterNet3）三档降噪，也可以关闭降噪。模型随安装包提供。按应用捕获音乐建议使用 Windows 11。浏览器通常以进程树为单位，不能保证只捕获单个标签页。开启监听时建议使用耳机，避免回声。

<details>
<summary>十段均衡器与音效板</summary>

![OneMic 十段均衡器，显示清晰人声预设及可拖动的频段](assets/screenshots/equalizer.png)

拖动频段圆点可调节人声音色。音效板支持逐条设置音量和快捷键，允许单独使用 F1–F24。按 `Ctrl+Shift+0` 停止音效。OneMic 的登录后共享和五个全局快捷键位于「设置 → OneMic」。

</details>

### 翻译、截图与剪贴板

- 在「设置 → 翻译」配置百度翻译 API Key，可填写 APPID 和翻译指令。文本翻译支持自动检测语言和长文本分段，也可以绑定快捷键框选屏幕区域进行图片翻译。
- 前台截图按应用归档。可选择通知弹出位置、显示时长和缩略样式。HDR 或全屏游戏可配置 Game Bar 回退，快捷键需与 Game Bar 一致。
- 启用外部截图接管后，OneBox 会监听指定目录，将游戏、Game Bar、Steam 或显卡工具生成的图片复制到归档目录，保留原图。
- 剪贴板历史保留最近 20 条文本和图片，按内容去重。可在设置页清空历史。

## 设置与本地数据

| 内容 | 保存位置 |
| --- | --- |
| 应用设置与翻译凭据 | `HKCU\Software\PowerAudioManager\App`，API Key 使用 Windows DPAPI 加密 |
| 音频设备热键和隐藏状态 | `HKCU\Software\PowerAudioManager\Devices` |
| 剪贴板历史 | `%LocalAppData%\OneBox\`，使用 Windows DPAPI 加密 |
| 性能与前台应用历史 | `%LocalAppData%\OneT1er\OneBox\` |
| 截图 | 「设置 → 截图」中选择的保存目录 |

使用翻译时，所选文本或图片会发送给百度翻译。获取网站图标时会访问对应站点，检查更新时会连接 GitHub。文档截图脚本使用示例数据，不读取桌面画面或录制麦克风。

## 开发与构建

使用 Windows x64、支持 Rust 2024 的稳定版 Rust、Visual Studio C++ 生成工具和 Windows SDK，以及 [global.json](global.json) 指定的 .NET 10 SDK。首次构建需要联网还原 Cargo 和 NuGet 依赖。

```powershell
dotnet tool restore
./scripts/rust.ps1 test --locked
./scripts/build-rust.ps1
./scripts/smoke-rust.ps1
./scripts/package-rust.ps1 -SkipBuild
```

- Rust 主程序、服务和硬件进程分别位于 `rust/src/main.rs`、`rust/src/svc/` 和 `rust/src/hardware/`。界面使用 Win32、Direct2D 和 DirectWrite。硬件库的 .NET 绑定位于 `rust/provider/`。
- 编译产物位于 `artifacts/rust-target/release/`。完整打包后可在 `artifacts/rust-packages/<时间>/output/` 找到安装包、便携包、更新包和校验值。
- `./scripts/smoke-rust.ps1 -WithService` 可验证本机服务和硬件读数。`./scripts/screenshots.ps1` 重新生成本文使用的界面截图。`OneBox.exe --audio-test` 使用合成信号检查降噪引擎。
- `src/` 保留原有 WPF 实现和音频资源。兼容性测试使用 `dotnet test tests/OneBox.Tests/OneBox.Tests.csproj -c Release`。

### GitHub Actions

推送到 `main` 或手动运行 [Build and release](https://github.com/OneT1er/OneBox/actions/workflows/release.yml) 将执行测试、打包并上传 `OneBox-win-x64` 构建产物。发布时同步更新 `Directory.Build.props`、`rust/Cargo.toml`、`rust/Cargo.lock` 和 [CHANGELOG.md](CHANGELOG.md)，再推送对应的 `vX.Y.Z` 标签。通过检查后，Actions 会上传完整发布文件和校验值。带预发布后缀的标签不会标记为 Latest。

## 贡献与致谢

欢迎通过 [Issues](https://github.com/OneT1er/OneBox/issues) 提交问题或建议。感谢 [memreduct](https://github.com/henrypp/memreduct)、[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)、[Velopack](https://github.com/velopack/velopack)、RNNoise、GTCRN、DeepFilterNet 和 ONNX Runtime 等开源项目。音频组件的许可和来源见 [Native](src/AudioStudio/Native/NOTICE.md) 与 [Models](src/AudioStudio/Models/NOTICE.md)。

OneBox 使用 [MIT License](LICENSE) 开源。

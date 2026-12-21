# kite-ext-focus

Kite 的**番茄钟 / 专注计时器**扩展：Rust + CPUI 纯 CPU 立即模式渲染（kite-sdk 0.2 / 插件 ABI v1），无 WebView、无 GPU。

![番茄钟截图](docs/screenshot.png)

## 扩展功能（关键字 `timer`）

在搜索框输入 `timer`（关键字 + 空格）进入番茄钟。ABI v1 的插件清单只有一个主关键字，旧版的多关键字别名（`pomo`、`focus`、`番茄`、`计时器` 等）不再注册为独立命令，请统一使用 `timer`。

- **三个阶段**：专注 25 分钟 / 短休息 5 分钟 / 长休息 15 分钟（25 分钟工作法）；顶部的阶段标签可随时切换并重置为该阶段，每完成 4 轮专注后「下一阶段」会进入长休息。
- **自绘环形进度**：用 `ui.canvas` 还原旧版 GPUI 的 206px 圆环（半径 88 / 11px 轨道、外圈微光细环、末端圆头端点），以及居中的 50px `MM:SS` 倒计时与 12px 状态文案。
- **状态**：计时中 / 已暂停 / 已完成。
- **操作**：开始专注（休息阶段同样由该按钮开始）、暂停、重置、下一阶段、再来一轮；沿用旧版的渐变主按钮 + 描边胶囊，按钮不带图标。
- **统计**：本次已完成的专注轮数，以及 4 个一轮的进度点。
- **复制进度**：把当前阶段、剩余时间与已完成轮数复制到剪贴板；宿主写入剪贴板并弹出提示，底部无图标文字链接短暂变为阶段色并显示「已复制到剪贴板」。
- **阶段结束提示**：专注自然走完显示「专注完成，休息一下」，休息结束显示「休息结束，继续出发」，并播放系统提示音；不会自动跳到下一阶段，由「下一阶段」或「再来一轮」决定后续。
- **视觉对齐旧版 GPUI 扩展**：顶部是 30px 全圆角阶段胶囊（选中为阶段色 tint 底 + 阶段色描边/文字，未选中为白色低透明底与细描边）与「本次已完成 0 轮」小胶囊；中间是圆环 + 文案 + 4 个 5px 进度点；底部是「重置 / 开始专注 / 下一阶段」与「复制进度」。深色主题沿用旧 Kite 配色（专注 `#7C9CFF` → `#A78BFA`、短休息 `#34D399` → `#22D3EE`、长休息 `#FBBF24` → `#FB7185`），浅色主题改用主题前景与更深的阶段色以保证可读。
- 界面跟随启动器主题（深色 / 浅色），适配 780×684 预览与 920×680 分离窗口；在扩展界面按 `Ctrl + D` 仍可分离为独立窗口。
- 计时基于 `Instant` 截止时间（墙钟）：运行时每 100ms 请求一次重绘，从截止时间计算剩余时长；暂停时保留剩余时长，继续时重新计算截止时间。

## 安装

Kite 启动器**不内置任何扩展**，推荐在 Kite 的 **设置 → 扩展商店** 搜索 `kite-ext-focus`（或「番茄钟」）后点击「安装」，扩展会被安装到 `%APPDATA%\Kite\extensions`。

也可以从本仓库的 [Releases](https://github.com/kite-official/kite-ext-focus/releases) 下载最新的
`kite-ext-focus-windows-x64.zip`，解压得到 `kite_ext_focus.dll`，放到 `%APPDATA%\Kite\extensions`；
或者设置环境变量 `KITE_PLUGIN_DIR` 指向 DLL 所在目录（设置后宿主只扫描该目录，适合本地开发与自动化测试）。

> 本扩展使用 kite-sdk 0.2 / 插件 ABI v1：DLL 导出 `kite_plugin_*` 符号并校验 CPUI `0.4.2`。
> 旧版 GPUI 协议（`kite_extension_entry_v1`）的 DLL 无法在 0.4.x 宿主中运行，需要用本仓库重新构建的 DLL 替换。

## 本地开发

扩展是独立的 Cargo crate，通过相对路径依赖**兄弟目录**中的 Kite SDK（`kite-sdk` 0.2，`cpui = "=0.4.2"` 精确版本）。目录布局：

```text
kite-official/
├─ kite/               # Kite 主仓库，提供 crates/kite-sdk
└─ kite-ext-focus/     # 本仓库
```

```powershell
# 在 kite-ext-focus 目录
cargo build --release --target-dir target
# 产物：target\release\kite_ext_focus.dll
cargo test --target-dir target

# 本地预览（可选）：把 DLL 放到单独的插件目录，用 KITE_PLUGIN_DIR 指向它
$w = "$PWD\dev-preview"
New-Item -ItemType Directory -Force "$w\plugins", "$w\data" | Out-Null
Copy-Item target\release\kite_ext_focus.dll "$w\plugins\"
$env:KITE_DATA_DIR = "$w\data"
$env:KITE_PLUGIN_DIR = "$w\plugins"
# 启动 kite.exe，输入 timer + 空格；无窗口渲染可用 kite-preview.exe <out.bmp> --ext-keyword timer --frames 4
```

- 不需要把本仓库放进 Kite 工作区，也不再需要 GPUI 工具链：`kite-sdk` 直接以路径依赖从源码编译。
- 依赖固定 `cpui = "=0.4.2"`，必须与宿主使用的 CPUI 版本完全一致；建议使用与宿主兼容的 Rust 工具链（CI 固定 `1.100.0-x86_64-pc-windows-msvc`）与 Windows x64 MSVC 目标。
- 不要把 `target/` 提交进仓库（已在 `.gitignore` 中）。

## 测试

`cargo test` 覆盖纯逻辑：三阶段时长、`Instant` 截止时间与暂停/继续、自然完成计轮与提示语、长休息判定、重置/切换阶段、复制摘要与倒计时取整。预览渲染（`kite-preview`）用于确认界面与宿主 ABI 加载。

## CI

`.github/workflows/release.yml` 是自包含工作流：检出本仓库到 `extension/`，检出 `kite-official/kite`（`main`，提供 `crates/kite-sdk` 0.2）到兄弟目录 `kite/`，用固定工具链 `1.100.0-x86_64-pc-windows-msvc` 运行 `cargo test` / `cargo build --release`；推送 `v*` 标签时把 `target\release\kite_ext_focus.dll` 打包为 `kite-ext-focus-windows-x64.zip` 并创建/更新 GitHub Release。

## 许可

MIT

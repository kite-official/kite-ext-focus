# kite-ext-focus

Kite 的**番茄钟 / 专注计时器**扩展：Rust + CPUI 纯 CPU 立即模式渲染（kite-sdk 0.3 / 插件 ABI v1），无 WebView、无 GPU。当前版本 **0.2.2**，面向 Kite v0.4.0。

![番茄钟截图](docs/screenshot.png)

## 扩展功能（关键字 `timer`）

在 Kite 搜索框输入 `timer`（关键字后的内容不会影响计时器），按 **Enter** 或点击搜索结果进入番茄钟；仅输入不会自动进入。进入后宿主只保留顶部的扩展标签头（名称、关键字、`×`、`Esc` 返回搜索、设置），**没有宿主搜索参数输入行**：按 `Esc` 或点击标签头的 `×` 返回搜索，按 `Ctrl+D` 由宿主分离为独立窗口（标题栏下直接是插件界面，没有搜索框）。ABI v1 的插件清单只有一个主关键字，旧版的多关键字别名（`pomo`、`focus`、`番茄`、`计时器` 等）不再注册为独立命令，请统一使用 `timer`。

- **三个阶段**：专注 25 分钟 / 短休息 5 分钟 / 长休息 15 分钟（25 分钟工作法）；顶部的阶段标签可随时切换并重置为该阶段，每完成 4 轮专注后「下一阶段」会进入长休息。
- **自绘环形进度**：用 `ui.canvas` 还原旧版 GPUI 的 206px 圆环（半径 88 / 11px 轨道、外圈微光细环、末端圆头端点），以及居中的 50px `MM:SS` 倒计时与 12px 状态文案。
- **状态**：计时中 / 已暂停 / 已完成。
- **操作**：开始专注（休息阶段同样由该按钮开始）、暂停、重置、下一阶段、再来一轮；沿用旧版的渐变主按钮 + 描边胶囊，按钮不带图标。
- **统计**：本次已完成的专注轮数，以及 4 个一轮的进度点。
- **复制进度**：把当前阶段、剩余时间与已完成轮数复制到剪贴板；宿主写入剪贴板并弹出提示，底部无图标文字链接短暂变为阶段色并显示「已复制到剪贴板」。
- **阶段结束提示**：专注自然走完显示「专注完成，休息一下」，休息结束显示「休息结束，继续出发」，并播放系统提示音；不会自动跳到下一阶段，由「下一阶段」或「再来一轮」决定后续。
- **视觉对齐旧版 GPUI 扩展**：顶部是 30px 全圆角阶段胶囊（选中为阶段色 tint 底 + 阶段色描边/文字，未选中为白色低透明底与细描边）与「本次已完成 0 轮」小胶囊；中间是圆环 + 文案 + 4 个 5px 进度点；底部是「重置 / 开始专注 / 下一阶段」与「复制进度」。深色主题沿用旧 Kite 配色（专注 `#7C9CFF` → `#A78BFA`、短休息 `#34D399` → `#22D3EE`、长休息 `#FBBF24` → `#FB7185`），浅色主题改用主题前景与更深的阶段色以保证可读。
- 界面跟随启动器主题（深色 / 浅色），适配主窗口预览与分离窗口。
- 计时基于 `Instant` 截止时间（墙钟）：运行时每 100ms 请求一次重绘，从截止时间计算剩余时长；暂停时保留剩余时长，继续时重新计算截止时间。

## 与旧版的差异与已知限制

- ABI v1 下只注册一个关键字 `timer`（旧版多关键字别名见上）；界面按旧版 GPUI 番茄钟还原，底层改为 CPUI 纯 CPU 即时渲染。
- 三阶段时长固定为 25 / 5 / 15 分钟，不提供自定义时长、音量或历史统计。

## 兼容性与安装

- **宿主**：Kite **v0.4.0** 及以上（Windows x64 MSVC）；
- **依赖与 ABI**：`kite-sdk` 0.3（Kite 插件 ABI v1：`Plugin` trait + `export_plugin!`，DLL 导出 `kite_plugin_*` 六个必选符号 + 可选 `kite_plugin_metadata` 元数据导出并校验 CPUI `0.4.2`）、`cpui = "=0.4.2"`（必须与宿主精确一致）；
- **当前版本**：**0.2.2**。旧版 GPUI 协议（`kite_extension_entry_v1`）的 DLL 无法在 Kite v0.4.0 中运行，需要用本仓库重新构建的 DLL 替换。

Kite 启动器**不内置任何扩展**，推荐在 Kite 的 **设置 → 扩展商店** 搜索 `kite-ext-focus`（或「番茄钟」）后点击「安装」，扩展会被安装到 `%APPDATA%\Kite\extensions`。商店安装的是本仓库最新的 Release，请确认版本为 **0.2.2** 或更新（`v0.1.x` 是旧版 GPUI 包，不能加载）。

也可以从本仓库的 [Releases](https://github.com/kite-official/kite-ext-focus/releases) 下载 **v0.2.2**（或更新的 0.2.x）的
`kite-ext-focus-windows-x64.zip`，解压得到 `kite_ext_focus.dll`，放到 `%APPDATA%\Kite\extensions`（或 `kite.exe` 同级的 `extensions\` 目录）；
或者设置环境变量 `KITE_PLUGIN_DIR` 指向 DLL 所在目录（设置后宿主只扫描该目录，适合本地开发与自动化测试）。

## 本地开发

扩展是独立的 Cargo crate，通过相对路径依赖**兄弟目录**中的 Kite SDK（`kite-sdk` 0.3，`cpui = "=0.4.2"` 精确版本）。目录布局：

```text
kite-official/
├─ kite/               # Kite 主仓库，提供 crates/kite-sdk
└─ kite-ext-focus/     # 本仓库
```

```powershell
# 在 kite-ext-focus 目录
cargo test --target-dir target
cargo build --release --target-dir target
# 产物：target\release\kite_ext_focus.dll

# 本地预览（可选）：把 DLL 放到单独的插件目录，用 KITE_PLUGIN_DIR 指向它
$w = "$PWD\dev-preview"
New-Item -ItemType Directory -Force "$w\plugins", "$w\data" | Out-Null
Copy-Item target\release\kite_ext_focus.dll "$w\plugins\"
$env:KITE_DATA_DIR = "$w\data"
$env:KITE_PLUGIN_DIR = "$w\plugins"
# 启动 kite.exe，在搜索框输入 timer 后按 Enter / 点击结果
# 无窗口渲染：kite-preview.exe "$w\shot.bmp" --ext-keyword timer --frames 4
# （kite-preview 可在 Kite 仓库用 cargo build --release -p kite-launcher --bin kite-preview 构建）
```

- 不需要把本仓库放进 Kite 工作区，也不再需要 GPUI 工具链：`kite-sdk` 直接以路径依赖从源码编译。
- 依赖固定 `cpui = "=0.4.2"`，必须与宿主使用的 CPUI 版本完全一致；建议使用与宿主兼容的 Rust 工具链（CI 固定 `1.100.0-x86_64-pc-windows-msvc`）与 Windows x64 MSVC 目标。
- 不要把 `target/` 提交进仓库（已在 `.gitignore` 中）。

## 测试

`cargo test --target-dir target`（12 个测试）覆盖纯逻辑：三阶段时长、`Instant` 截止时间与暂停/继续、自然完成计轮与提示语、长休息判定、重置/切换阶段、复制摘要与倒计时取整。预览渲染（`kite-preview`）用于确认界面与宿主 ABI 加载。

## CI 与发布

`.github/workflows/release.yml` 是自包含工作流：检出本仓库到 `extension/`，检出 `kite-official/kite`（`ref: main`，提供 `crates/kite-sdk` 0.3 / CPUI 0.4.2）到兄弟目录 `kite/`，用固定工具链 `1.100.0-x86_64-pc-windows-msvc` 运行 `cargo test --target-dir target` / `cargo build --release --target-dir target`，把 `kite_ext_focus.dll` 打包为 `kite-ext-focus-windows-x64.zip` 并上传 artifact。

- 推送 `main`、PR 或手动 `workflow_dispatch` 会运行测试 / 构建并上传 zip artifact；
- 推送 `v*` 标签时额外创建 / 更新 GitHub Release 并附带该 zip；
- Kite `v0.4.0` 打标签后可将工作流里的 `ref` 固定到该标签。

## 相关链接

- Kite 官网：<https://kite-official.github.io/>
- 扩展开发指南（GUIDE）：<https://kite-official.github.io/GUIDE.md>
- Kite 主仓库：<https://github.com/kite-official/kite>
- 本仓库 Releases：<https://github.com/kite-official/kite-ext-focus/releases>

## 许可

MIT

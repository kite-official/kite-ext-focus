# kite-ext-focus

Kite 的**番茄钟 / 专注计时器**扩展，原生 Rust + GPUI 实现，无 WebView。

![番茄钟截图](docs/screenshot.png)

## 扩展功能（关键字 `timer`）

输入 `timer`（或 `pomo`、`focus`、`番茄`、`番茄钟`、`计时器`、`专注`、`计时`、`jsq`、`fq`、`dd`）回车进入：

- **三个阶段**：专注 / 短休息 / 长休息，25 分钟工作法；
- **自绘环形进度**与倒计时，状态显示「计时中 / 已暂停 / 已完成」；
- **操作**：开始专注、暂停、重置、下一阶段、再来一轮；
- **统计**：本次已完成的轮数；
- **复制进度**：把当前阶段、剩余时间与已完成轮数复制到剪贴板；
- 阶段结束时给出提示（「专注完成，休息一下」/「休息结束，继续出发」）。

在扩展界面按 `Ctrl + D` 可分离为独立窗口。

## 安装

Kite 启动器**不内置任何扩展**，推荐在 Kite 的 **设置 → 扩展商店** 搜索 `kite-ext-focus`（或「番茄钟」）后点击「安装」，
扩展会被安装到 `%APPDATA%\Kite\extensions`。

也可以从本仓库的 [Releases](https://github.com/kite-official/kite-ext-focus/releases) 下载最新的
`kite-ext-focus-windows-x64.zip`，解压得到 `kite_ext_focus.dll`，放到 `%APPDATA%\Kite\extensions`
（或 `kite.exe` 同级的 `extensions\` 目录、`kite.exe` 旁边）。

## 本地开发

扩展必须与启动器在同一个 Cargo 工作区、用同一工具链编译（框架会校验 ABI 版本）：

```powershell
git clone https://github.com/kite-official/kite
git clone https://github.com/kite-official/kite-ext-focus kite/extensions/kite-ext-focus
cd kite
cargo build -p kite-launcher -p kite-ext-focus
# 运行 target\debug\kite.exe，本地构建的扩展 DLL 会被自动发现
```

## CI

`.github/workflows/release.yml` 调用 [kite-build-actions](https://github.com/kite-official/kite-build-actions)
的 `build-extension.yml`：检出 `kite_ref` 指定的 Kite 工作区，把本仓库拷入 `extensions/ext-under-test`，
用固定工具链 `1.100.0-x86_64-pc-windows-msvc` 运行测试并编译 `cdylib`，打包 `kite-ext-focus-windows-x64.zip`；
推送 `v*` 标签时创建 GitHub Release 并附带该 zip。

## 许可

MIT

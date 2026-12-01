# eDEX

**[eDEX-UI](https://github.com/GitSquared/edex-ui) 的 Rust 内核重写版。**

[English](README.md) · [架构说明](docs/ARCHITECTURE.md) · [踩坑记录](docs/LESSONS.md)

![eDEX](docs/ui-desktop.png)

原版是 Electron 12 + 762 个 npm 包 + 一个必须 `electron-rebuild` 才能用的
`node-pty` 原生模块。这个版本保留了它好看的部分——21 套主题、字体、音效、19 套键盘
布局、地球点云、整套视觉语言——把底下的东西换掉了：

- **`edex-core`** 是纯 Rust 库：系统采样、ConPTY 终端、文件系统、套接字、连通性探测、
  设置。不依赖窗口库、不依赖异步运行时、不依赖 Tauri。
- **一套协议**（`edex-proto`）承载全部命令与事件：桌面版走 Tauri IPC，本地服务版走
  WebSocket，静态 demo 走假数据。前端不知道自己连的是哪个。
- **单个 13.9 MB 可执行文件**，运行时不带 Node、不带 npm。

## 功能

**终端**：五个标签（`Ctrl+1..5`），每个独立 ConPTY 会话、独立滚动缓冲；正确响应
resize 与退出；每个会话保留 64 KiB 输出用于回放，晚挂载的窗口不会白屏。

**系统**：逐核 CPU 与频率、负载；内存/交换；磁盘用量；网卡吞吐；CPU 占用最高的进程；
运行时间、主机、系统、架构。

**文件**：主目录/磁盘盘符、面包屑、类型图标、过滤框；原地预览文本、PDF、媒体；右键菜单
（预览 / 用系统程序打开 / 复制路径 / 复制文件名）；`Ctrl+P` 模糊查找。

**网络**：套接字表（listen 优先）、TCP 握手延迟与丢包、默认网关与 DNS、公网 IP + 城市 +
ISP，并在地球上打点。

**界面**：21 套原版主题（**含 `injectCSS` 带来的布局变化**）、19 套键盘布局、
13 个音效、开机动画、设置页（`Ctrl+Shift+S`，所有值都会校验并持久化）。

| `tron` | `tron-notype` | `navy-disrupted` |
|---|---|---|
| ![](docs/layout-tron.png) | ![](docs/layout-tron-notype.png) | ![](docs/layout-navy-disrupted.png) |

## 安装

从 [Releases](https://github.com/uiokyu/edex-next/releases) 下载：

| 文件 | 说明 |
|---|---|
| `eDEX_0.1.0_x64-setup.exe` | NSIS 安装包，5.6 MB，开始菜单快捷方式 |
| `edex-0.1.0-windows-x64.zip` | 便携版，6.7 MB，解压运行 `eDEX.exe` |

**环境要求**：Windows 10 1803+ / Windows 11（x64）+ WebView2 运行时（现行系统自带）。
不需要管理员权限、Node 或 Python。

便携版会把 `settings.json` 和 `webview2\` 放在 exe 同级目录，可以直接放 U 盘。

### 自己编译

```bash
# 需要 Rust 1.85+ 与 Node 20+
npm --prefix ui install
npm --prefix ui run build
cargo build --release -p edex-desktop
# → target/release/edex-desktop.exe

# 可选：安装包与便携包
npm --prefix apps/desktop install
npm --prefix apps/desktop run build
pwsh -File scripts/make-portable.ps1
```

## 使用

| 快捷键 | 功能 |
|---|---|
| `Ctrl+1` … `Ctrl+5` | 切换终端标签 |
| `Ctrl+P` | 当前目录模糊查找 |
| `Ctrl+Shift+S` | 设置 |
| `Ctrl+Shift+T` | 主题选择器 |
| `Ctrl+Shift+K` | 清屏 |
| `Ctrl+L` | 文件面板回到主目录 |
| `Esc` | 关闭浮层 |

配置在 `%APPDATA%\edex\settings.json`（便携模式则在与 exe 同级），字段：
`theme`、`keyboard`、`shell`、`cwd`、`termFontSize`（8–40）、`sampleIntervalMs`
（250–10000）、`topProcesses`（1–512）、`audio`、`bootIntro`、`forceFullscreen`、`kiosk`。

不开窗口也能跑同一套内核与界面（调试/无头测试用）：

```bash
cargo run -p edex-serve --release -- --port 7333
# → http://127.0.0.1:7333
```

## 架构

```
crates/edex-proto/     前后端共享的协议类型
crates/edex-core/      采样、PTY、文件、套接字、连通性、设置
apps/desktop/          Tauri 2 外壳（src-tauri/ 才是 Rust 工程）
apps/serve/            HTTP + WebSocket 外壳，UI 内嵌
ui/                    Vite + TypeScript + xterm.js
```

详细设计、旧模块到新模块的映射、以及本次踩过的 Windows 坑，见
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

## 质量门禁

```bash
cargo test --workspace        # 56 个测试
pwsh -File scripts/smoke.ps1  # 启动真实 release exe 做冒烟测试
```

两条回归被写成了测试而不是靠自觉：除 `process.rs` 外任何文件调用 `Command::new`
都会让测试失败（GUI 进程 spawn 控制台程序必须带 `CREATE_NO_WINDOW`）；PTY 会话必须
可回放（核心保留 64 KiB 尾部输出）。

## 现状

已在 Windows 11 上验证通过：上面“功能”里的全部内容。

尚未实现：按连接定位（GeoIP）、窗口透明/亚克力、自动更新、CI、MSI；Linux/macOS 只在
`edex-serve` 模式下可用但未测试。

## 故障排查

- **窗口一闪就退**：看 `%APPDATA%\edex\desktop.log`（或 exe 同级），通常会弹窗提示。
  多数是 WebView2 运行时缺失或损坏。
- **白屏**：用 `cargo build` 的开发版没内嵌 UI，会去连 `localhost:5173`；请用
  `cargo build --release -p edex-desktop`。
- **设置不保存**：`%APPDATA%` 不可写时会回落到 exe 同级的 `settings.json`。

## 许可

原版 [eDEX-UI](https://github.com/GitSquared/edex-ui) 由 **Gabriel Saillard
(GitSquared)** 以 GPL-3.0 发布。`ui/public/assets` 下的美术资源（主题、字体、音效、
键盘布局、地球数据）原样沿用，版权归原作者；其余（Rust 内核、Tauri 外壳、TypeScript
前端）为本项目新写。

作为衍生作品，本仓库整体为 **GPL-3.0-or-later**，详见 [LICENSE](LICENSE)。
与原版作者无隶属或背书关系。

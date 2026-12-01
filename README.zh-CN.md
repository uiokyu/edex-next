# eDEX

**用 Rust 内核重写的 [eDEX-UI](https://github.com/GitSquared/edex-ui)。**

**简体中文** · [English](README.md) · [架构说明](docs/ARCHITECTURE.md) · [踩坑记录](docs/LESSONS.md)

[![License: GPL v3](https://img.shields.io/badge/license-GPLv3-blue.svg)](LICENSE)
[![Platform: Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-0078d4.svg)](#环境要求)
[![Core: Rust](https://img.shields.io/badge/core-Rust-dea584.svg)](crates/edex-core)
[![Shell: Tauri 2](https://img.shields.io/badge/shell-Tauri%202-24c8db.svg)](apps/desktop)

![eDEX](docs/ui-desktop.png)

原版是 Electron 12、762 个 npm 依赖，外加一个必须 `electron-rebuild` 才能用的
`node-pty` 原生模块。这个版本保留了让它好看的那些东西——主题、字体、音效、键盘布局、
地球点云、整套视觉语言——把底下的实现全部换掉：

- **`edex-core`** 是纯 Rust 库：系统采样、ConPTY 终端、文件系统、套接字表、连通性探测、
  设置。不依赖窗口库，不依赖异步运行时，也不依赖 Tauri。无论驱动它的是桌面窗口、浏览器
  还是测试程序，它跑的都是同一份代码。
- **一套协议**（`edex-proto`）承载全部命令与事件。桌面壳通过 Tauri IPC 通信，本地服务壳
  通过 WebSocket 通信，静态 demo 用假数据。前端并不知道自己连的是哪一个。
- **单个 13.9 MB 可执行文件**，运行时不带 Node、不带 npm、不需要 `node_modules`。

---

## 功能

**终端**
- 五个标签页（`Ctrl+1..5`），每个都有独立的 ConPTY 会话、滚动缓冲和光标
- 正确响应窗口 resize、上报子进程退出；每个会话保留 64 KiB 输出用于回放，晚挂载的窗口
  不会出现空白终端
- 完整 UTF-8、鼠标上报、括号粘贴（由 xterm.js 提供）

**系统**
- 逐核 CPU 占用与频率、负载均值；内存与交换分区；所有已挂载磁盘及用量条；网卡吞吐；
  按 CPU 排序的进程
- 运行时间、主机名、系统版本、架构

**文件**
- 主目录/盘符、面包屑、类型图标、过滤框
- 原地预览文本、PDF（PDF.js）与媒体文件；需要时用系统程序打开
- 右键菜单：预览 / 用系统程序打开 / 复制路径 / 复制文件名
- 在当前目录内模糊查找（`Ctrl+P`）

**网络**
- 从操作系统读取的套接字表，监听端口优先
- 到三个可达目标的 TCP 握手延迟与丢包率
- 默认网关与 DNS
- 公网 IP、城市、地区、运营商，并在地球上打标记

**界面**
- 全部 21 套原版主题，**包含它们由 `injectCSS` 带来的布局差异**
  （`-notype` 隐藏键盘、`disrupted` 整体右移、`typeleft` 交换左右面板……），
  见[下文](#主题也会改变布局)
- 全部 19 套原版键盘布局，可选择，并对真实按键高亮
- 音效、开机动画，以及一个会校验并持久化每一项设置的设置页（`Ctrl+Shift+S`）

---

## 截图

| `tron` | `tron-notype` | `navy-disrupted` |
|---|---|---|
| ![](docs/layout-tron.png) | ![](docs/layout-tron-notype.png) | ![](docs/layout-navy-disrupted.png) |

<details>
<summary>更多：主题选择器、模糊查找、浅色主题</summary>

![主题选择器](docs/ui-preview-themes.png)
![模糊查找](docs/ui-preview-finder.png)
![interstellar 主题](docs/ui-preview-interstellar.png)

</details>

### 主题也会改变布局

21 套主题用的都是原版文件，其中一半带 `injectCSS`，作用不只是换配色，而是重排界面。
这些选择器是写给 Electron DOM 的，所以本版把 CSS 归类后映射到布局类
（`layout-hide-keyboard`、`layout-fs-full`、`layout-disrupted` ……），而配色、
字体、终端颜色、地球颜色仍取自同一份 JSON。上面 `tron-notype` 没有键盘、文件管理器
占满宽度，`navy-disrupted` 整体右移，都是这么来的。
截图由 serve 模式配合 `?theme=` 与 `?host=` 覆盖参数生成，因此仓库里不会出现真实的
主机名或用户目录。

---

## 安装

### 预编译版本

到 [Releases 页面](https://github.com/uiokyu/edex-next/releases) 下载：

| 文件 | 说明 |
|---|---|
| `eDEX_0.1.0_x64-setup.exe` | NSIS 安装包，5.6 MB，装完有开始菜单入口，按用户安装 |
| `edex-0.1.0-windows-x64.zip` | 便携版，6.7 MB，解压后运行 `eDEX.exe` |

便携版是真正的便携：它会把 `settings.json` 和 `webview2\` 配置目录写在 exe 同级，
可以直接放 U 盘里。

### 环境要求

- Windows 10 1803+ 或 Windows 11（x64）
- [WebView2 运行时](https://developer.microsoft.com/microsoft-edge/webview2/)——现行
  Windows 已内置，缺失时安装包会给出链接
- 不需要管理员权限，不需要 Node，不需要 Python

### 从源码编译

```bash
# 需要 Rust 1.85+ 与 Node 20+
npm --prefix ui install
npm --prefix ui run build

cargo build --release -p edex-desktop
# → target/release/edex-desktop.exe   （双击运行）

# 可选：Windows 安装包 + 便携包
npm --prefix apps/desktop install
npm --prefix apps/desktop run build      # → target/release/bundle/nsis/eDEX_<ver>_x64-setup.exe
pwsh -File scripts/make-portable.ps1     # → dist/edex-<ver>-windows-x64.zip
```

从资源管理器或普通终端启动即可，`Alt+F4` 退出。

---

## 使用

| 快捷键 | 功能 |
|---|---|
| `Ctrl+1` … `Ctrl+5` | 切换终端标签 |
| `Ctrl+P` | 在当前目录模糊查找 |
| `Ctrl+Shift+S` | 设置 |
| `Ctrl+Shift+T` | 主题选择器 |
| `Ctrl+Shift+K` | 清空终端 |
| `Ctrl+L` | 文件面板回到主目录 |
| `Esc` | 关闭浮层 |
| 单击 / 双击文件 | 预览 / 用系统程序打开 |

### 配置

设置保存在 `%APPDATA%\edex\settings.json`；便携模式下则保存在 exe 同级。每个字段都可以
在设置页里改，保存前会做校验与范围钳制。

| 字段 | 含义 |
|---|---|
| `theme` | 主题 id，可取 `ui/public/assets/themes` 下的任意文件名 |
| `keyboard` | 键盘布局 id，可取 `ui/public/assets/kb_layouts` 下的任意文件名 |
| `shell` | 启动的 shell（`powershell.exe`、`cmd.exe`、`wsl.exe`……） |
| `cwd` | 新终端与文件面板的起始目录 |
| `termFontSize` | 8–40 |
| `sampleIntervalMs` | 250–10000 |
| `topProcesses` | 1–512 |
| `audio`、`bootIntro`、`forceFullscreen`、`kiosk` | 布尔值 |

### 不开窗口运行

同一套内核与界面也可以通过 HTTP 提供，用于调试或无头测试：

```bash
cargo run -p edex-serve --release -- --port 7333
# → http://127.0.0.1:7333   （完全不涉及 WebView2）
```

截图与主题布局检查就是这样生成的。参数：`--port`、`--no-open`、`--dist <dir>`。

---

## 架构

```
crates/edex-proto/     前后端共享的通信类型（serde）
crates/edex-core/      采样、PTY、文件系统、套接字、连通性、设置
apps/desktop/          Tauri 2 外壳：窗口、IPC 桥、权限声明
  └─ src-tauri/        Tauri CLI 实际构建与打包的 crate
apps/serve/            HTTP + WebSocket 外壳，UI 内嵌在二进制里
ui/                    Vite + TypeScript + xterm.js 前端
vendor/infer/          为绕过一个 rustc ICE 打的一行补丁，见架构文档
```

内核持有线程与状态，前端很薄。前端发送 `CoreCommand`（`pty_open`、`pty_input`、
`pty_resize`、`pty_close`、`set_theme`……），接收 `CoreEvent`（`snapshot`、
`pty_data`、`pty_exit`、`notice`）。`ui/src/bridge.ts` 在运行时决定走 Tauri IPC、
WebSocket 还是离线 demo。

设计取舍、旧模块到新模块的映射、以及本次踩过的 Windows 坑，都在
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。重写过程中犯过的错和由此定下的规则，在
[docs/LESSONS.md](docs/LESSONS.md)。

---

## 质量门禁

```bash
cargo test --workspace        # 56 个测试：解析器、PTY 生命周期、RPC、spawn 策略
pwsh -File scripts/smoke.ps1  # 启动真实 release exe 做冒烟测试
```

冒烟测试检查三件单元测试覆盖不到的事：窗口是否出现、日志是否显示 setup 完成且没有回落到
dev server、以及子进程是否创建了可见的控制台窗口。

两条回归被写成了测试，而不是靠自觉：

- `crates/edex-core/tests/spawn_policy.rs`：除 `process.rs` 外任何文件出现
  `Command::new` 就让测试失败（GUI 二进制 spawn 控制台程序必须带 `CREATE_NO_WINDOW`，
  否则 Windows 每隔几秒闪一个黑框）。
- PTY 会话必须可回放：核心为每个会话保留 64 KiB 尾部输出，前端在“订阅晚于 shell 打印
  banner”时主动索要这段输出。

---

## 现状

已在 Windows 11 上验证通过：[功能](#功能)一节里的全部内容。

尚未实现：

- 按连接定位（GeoIP，目前只定位公网 IP）
- 窗口透明 / 亚克力效果
- 自动更新、CI、MSI 打包
- Linux/macOS：内核原则上可移植，`edex-serve` 在任何有浏览器的系统上都能跑，但只在
  Windows 上做过测试

---

## 故障排查

**窗口一闪就退。**
看 `%APPDATA%\edex\desktop.log`（或 exe 同级的 `edex-desktop.log`），同时会弹出提示框。
最常见原因是 WebView2 运行时缺失或损坏。

**窗口白屏。**
用 `cargo build` 编出来的开发版没有内嵌 UI，会去连 `http://localhost:5173`。请用
`cargo build --release -p edex-desktop`，或同时启动 Vite dev server。

**设置没有保存。**
`%APPDATA%` 不可写时，程序会回落到 exe 同级的 `settings.json`。两个位置启动时都会检查。

---

## 署名与许可

本项目是 **Gabriel Saillard（GitSquared）** 以 GPL-3.0 发布的
[eDEX-UI](https://github.com/GitSquared/edex-ui) 的重写版。`ui/public/assets` 下的美术
资源（主题、字体、音效、键盘布局、地球数据）原样沿用，版权归原作者所有；其余部分
（Rust 内核、Tauri 外壳、TypeScript 前端）是为本项目新写的代码。

因为属于衍生作品，本仓库整体以 **GPL-3.0-or-later** 授权，详见 [LICENSE](LICENSE)。

与原版作者无隶属或背书关系。

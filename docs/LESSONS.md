# 重写 eDEX 时的 Rust / Windows 教训

这份清单来自一次真实的重写（eDEX-UI → Rust 核心 + Tauri 2）。每一条都对应一个**实际发生过的故障**，
写的是"下次怎么避免"，不是"这次哪里不好"。

---

## 一、Windows 进程与平台

### 1. GUI 子系统 spawn 控制台程序，必须 `CREATE_NO_WINDOW`

- **症状**：软件每 1–4 秒闪一个黑框，任务栏跟着冒出来。
- **原因**：`#![windows_subsystem = "windows"]` 的进程没有控制台；`std::process::Command::new("netstat")`
  默认不带 `CREATE_NO_WINDOW`，Windows 就给子进程新建一个**可见**控制台窗口。
- **规则**：所有子进程走统一入口，不要散落 `Command::new`：

  ```rust
  pub fn hidden_command<S: AsRef<OsStr>>(program: S) -> std::process::Command {
      let mut cmd = std::process::Command::new(program);
      #[cfg(windows)]
      { use std::os::windows::process::CommandExt; cmd.creation_flags(0x0800_0000); }
      cmd
  }
  ```

- **已固化**：`crates/edex-core/tests/spawn_policy.rs` 扫描源码，除 `process.rs` 外出现 `Command::new(` 直接测试失败。

### 2. 不要在定时器上 spawn 子进程

- **症状**：套接字面板每 4 秒跑一次 `netstat -ano`，既闪窗又慢（每次几十到几百毫秒）。
- **规则**：热路径优先用系统 API（TCP 表用 `GetExtendedTcpTable`），退而求其次：核心侧缓存 +
  合理 TTL（我给网关/DNS 加了 60 秒缓存，套接字还没做）。**绝不让 UI 的刷新频率决定子进程的频率。**

### 3. spawn 的返回值不能丢，参数不能交给 shell 拼

- **症状**：`cmd /C start "" <url>` 里带引号的 exe 被当成程序名，`spawn()` 的结果又被忽略，
  于是"打开浏览器"静默失败，很久才被发现。
- **规则**：`spawn()`/`output()` 的 `Result` 必须处理并向用户暴露；能用 `Command::args` 直接传参就不要
  经 `cmd /c`；确需 shell 时，把"程序名"和"参数"分开构造并验证退出码。

---

## 四、资源生命周期（最容易写错的一类）

### 4. 先订阅，再启动

- **症状**：终端空白——shell 启动时打印的 banner/提示符发生在 WebView 订阅事件之前，永久丢失。
- **规则**：任何会立刻产生输出的资源，顺序必须是 *建立订阅 → 启动资源*。UI 侧同理：
  `mount()` 里不要顺手激活第一个 tab，等事件桥接完成后再 `activate(0)`。

### 5. 注册与线程启动必须原子

- **症状**：`cmd /c echo` 这类瞬间退出的进程在"插入会话表"之前就被回收，留下幽灵会话，
  同名 session 永远报 "already exists"。
- **规则**：检查 + 插入在同一把锁内完成，且**先注册、后起线程**；回收线程永远晚于注册。

### 6. 长驻进程要显式定义"锁中毒"策略

- **症状**：一个线程 panic 导致 `Mutex` 中毒，随后所有 `.lock().unwrap()` 连锁 panic，整个核心死掉。
- **规则**：要么全场用 `sync::lock()` 这类容错封装（`unwrap_or_else(|e| e.into_inner())`），
  要么一开始就选无中毒的类型（`parking_lot`）。**不要混用两种风格**。

### 7. 输出要可重放，而不是假设订阅永远赶得上

- **规则**：PTY/日志/事件流在核心保留一个有上限的滚动缓冲（我用了 64 KiB），并提供
  `replay(session)`；前端发现"打开后没收到任何输出"就回放一次。这比调整 `sleep` 毫秒数可靠得多。

---

## 五、数据格式移植

### 8. 逐字段清点，禁止静默丢弃

- **症状**：21 个主题 JSON 都搬过来了，但 12 个主题里的 `injectCSS`（真正改布局的部分）被完全忽略，
  于是"主题只是换配色"。
- **规则**：移植一个格式时，先列出**全部顶层键**，对每个键写"实现 / 映射 / 明确不支持（并说明）"。
  迁移脚本或测试里加一条断言：未知键必须报错或记录，不能悄悄跳过。

### 9. 移植完要写对照测试

- **规则**：对每个上游样例断言"输入 → 我们这边的语义"。例如主题到布局类：

  ```text
  tron-notype      → layout-hide-keyboard + layout-fs-full
  navy-disrupted   → layout-disrupted
  cyborg-focus     → layout-focus
  ```

  这些断言能用 CDP/无头浏览器跑（读 `body.className` + `getComputedStyle`），比肉眼看截图可靠。

---

## 六、错误处理与语义

### 10. 持久化失败不该回滚内存状态

- **症状**：`apply_settings` 在写文件失败时返回 `Err`，导致"设置页保存失败"，而其实设置完全可以本次生效。
- **规则**：区分"应用"和"持久化"。应用成功即返回，持久化失败降级为告警（并尝试备用路径：
  用户目录 → exe 同级便携文件）。

### 11. 启动失败必须可见

- **症状**：WebView2 建不了数据目录时只抛 `os error 5`，窗口直接闪退，没有任何提示。
- **规则**：`setup()` 里任何可能失败的关键步骤，失败时写日志 + 弹 `MessageBoxW`（GUI 程序没有 stderr），
  再 `exit`。不要靠 panic 的默认行为。

### 12. "环境事实"要一开始就建模

- **规则**：`%APPDATA%` 可能不可写、`%TEMP%` 可能被策略封、程序可能从只读介质运行。
  这类事实要在第一个版本就做成探测 + 回退（我们是事后补的：webview 数据目录、settings、日志三处）。

---

## 七、构建与工具链

### 13. release 与 dev 的差异必须由"产物冒烟测试"覆盖

- **症状**：`cargo build --release` 出来的 exe 仍然去连 `localhost:5173`（Tauri 缺 `custom-protocol`），
  看起来像"白屏/闪退"。单元测试永远发现不了。
- **规则**：定义"完成"= **产物被启动过**。发布流程里必须有一步：启动 exe、等 5 秒、断言进程存活 +
  窗口存在（或读日志断言关键行）。

### 14. 遵循框架期望的目录布局

- **症状**：把 Tauri 工程放在 `apps/desktop/`（而不是 `apps/desktop/src-tauri/`），`tauri build`
  找不到 `src-tauri`，打包只能手搓。
- **规则**：框架有约定就照约定放，别为了"好看的 workspace 结构"跟工具链对着干。

### 15. 工具链怪癖要记录

- `cargo check` 在混合构建后可能报假的 metadata/rlib 错误 → 以 `cargo build` 为准。
- 某些 crate 会触发 rustc ICE → 用 `[patch]` 指向本地修补副本（`vendor/infer`），并在文档里写清楚原因。
- 版本敏感的依赖（`sysinfo`）要锁版本，并在升级时跑真实采集测试。

---

## 八、测试

### 16. 三层测试，缺一不可

| 层 | 例子 | 抓什么 |
|---|---|---|
| 纯函数/解析器 | `route print`、`netstat`、`resolv.conf` 的 fixture | 解析逻辑、平台差异 |
| 集成 | 真实 PTY 起 PowerShell、RPC 往返 | 生命周期、顺序、协议 |
| 产物冒烟 | 启动 exe / 无头浏览器点一下 | 构建特性、权限（ACL）、资源缺失 |

### 17. 把教训变成测试

文档会被忘记，测试不会。目前落地的两条：

- `spawn_policy.rs`：子进程只能从 `hidden_command` 走。
- PTY 生命周期：`open` 后必须能 `replay` 到 banner（集成测试）。

---

## 九、协作与表达

### 18. 不要把"没做完"写成"刻意差异"

- **症状**：README 里把缺失的地球/主题能力描述成"intentionally different"，被用户当场识破。
- **规则**：文档只有两种状态——**已实现**（附验证方式）或 **TODO**（附原因和计划）。不存在"设计如此"。

### 19. "完成"的定义

产物能跑 + 用户可见行为验证 + 相关测试绿。三者缺一，就只能说"写好了，未验证"。

### 20. 不要在源码上做批量文本替换

- **症状**：用 PowerShell `.Replace` 改 Rust/TS，出现了：反引号被当转义符吞掉（模板字符串被破坏）、
  CRLF/LF 不匹配导致替换**静默不生效**（却当成功继续构建）、中文字符被破坏。
- **规则**：结构化编辑用编辑工具/patch；必须脚本化时用 `-replace` 的正则 + 明确编码（UTF8 无 BOM），
  并且**每次改完 grep 验证符号真的出现**。构建通过不等于改动生效。

---

## 附：下次开工前的检查单

1. 先跑通"空窗口 + 一个面板"，再堆功能。
2. 第一版就建 `hidden_command`、`sync::lock`、日志、错误弹窗。
3. 任何"从上游搬数据"的任务，先列字段清单。
4. 任何定时任务想清楚：能不能用 API、要不要缓存、会不会闪 UI。
5. 任何事件流资源：先订阅后启动，并保留可回放缓冲。
6. 交付前：release 产物启动 + 截图 + 测试，三样都过。

# yo-monitor

**1.0.0 · Windows x64 · Yooioi**　|　[English](README.md) · 简体中文

平时用一条悬浮条查看电脑负载。内存占用升高、风扇突然加速时，展开面板就能查看进程排行、硬件温度和最近的下载速率。

![yo-monitor 悬浮条、深色内存排行和浅色温度面板](docs/images/overview-zh.png)

[观看 24 秒产品短片](yo-monitor.mp4) · 中文字幕，原创配乐。短片和展示图均使用示例数据。

## 主要功能

- **两种窗口**　悬浮条为 352 × 44，主面板为 400 × 604，单位为逻辑像素。两个窗口均随 Windows 缩放。按住背景可拖动，悬浮条默认位于普通应用下方。
- **五个指标环**　点击内存、CPU、磁盘或网络，查看对应指标排名前八的进程。点击温度，查看传感器读数和下载曲线。
- **清理内存**　点击悬浮条左侧或主面板语言按钮旁的圆形 Logo。结果停留 3 秒，两个入口共用 15 秒冷却时间。
- **桌面控制**　支持中英文、深浅主题、透明度、窗口置顶和静默启动。偏好保存在当前 Windows 用户的本机配置中。

## 技术栈

| 模块 | 实现 |
| --- | --- |
| 界面 | Microsoft Edge WebView2、HTML、CSS、JavaScript、Canvas |
| 桌面主程序 | Rust、Tauri 2、sysinfo、Windows 性能计数器和 ETW |
| 硬件传感器 | WMI、NVML、Windows 存储接口和 LibreHardwareMonitor |
| 采集器 | 自带运行时的 .NET 10 x64 程序、TraceEvent 和 WinForms 驱动向导 |
| 分发 | 主程序和对应版本的采集器打包为便携 ZIP |

## 环境要求

**直接使用**需要 64 位 Windows 10 或 11，以及 [WebView2 运行时](https://developer.microsoft.com/microsoft-edge/webview2/)。便携包包含采集器所需的运行时和 PawnIO 安装包，无需另装 .NET SDK。

**从源码构建**需要在 Windows x64 上准备以下工具，并确保可以在 PowerShell 中调用。

1. Visual Studio 生成工具，勾选「使用 C++ 的桌面开发」、MSVC 和 Windows SDK。
2. [Rust 稳定版](https://rustup.rs/)，使用 `x86_64-pc-windows-msvc` 工具链。
3. [Node.js 和 npm](https://nodejs.org/)、[.NET 10 SDK](https://dotnet.microsoft.com/download/dotnet/10.0)。

首次构建需要下载 npm、Cargo 和 NuGet 依赖。项目无需数据库、服务器、账号或 API 密钥。

## 快速开始

### 运行便携版

1. 将 `yo-monitor-1.0.0-win-x64.zip` **完整解压**到固定目录。保留主程序旁的 `resources` 文件夹和其中的 `yo-monitor-collector.exe`。
2. 正常双击 `yo-monitor.exe`。默认显示简体中文，点击底栏的 **EN** 可切换为英文。
3. 首次显示窗口时会启动采集器。每次启动应用，Windows 都可能为采集器请求一次管理员授权。拒绝后仍可查看基础指标，部分温度和单进程网络数据可能缺失。
4. 如果出现 PawnIO 提示，点击**安装并检测**。向导会校验内置安装包、安装驱动、启动服务并确认 CPU 温度读数。也可以点**稍后**。驱动支持离线安装，清理内存无需安装该驱动。

### 看懂面板

| 页面 | 指标含义 |
| --- | --- |
| RAM | 环形数值显示全系统内存占用。列表右上角的合计只统计当前排行中的进程。 |
| CPU | 显示整体负载和进程排行，单进程占用按逻辑处理器数量归一化。 |
| 磁盘 | 环形数值显示磁盘活动时间占比。标题显示读写速率，每行列出该进程在采样间隔内的读写量。 |
| 网络 | 指标环和悬浮条显示下载与上传速率之和。下方按双向流量之和排序，分列显示下载和上传。 |
| 温度 | 指标环显示当前有效温度的最高值，风扇转速单独显示。下方保留最近 60 次下载速率采样，悬停可查看采样时间与速率。 |

**清理内存**会请求 Windows 缩减部分应用的工作集。只有可见窗口全部最小化、CPU 和读写活动较少、当前权限可访问的应用才会进入清理范围。前台进程、关键进程、监控程序自身和 Windows 目录下的程序会被跳过。界面显示全系统可用物理内存的净增量，其他应用也会影响这个数字。恢复应用时可能需要重新加载部分内存页。

**结束任务**会在确认后终止选中的进程。勾选状态可跨页面保留，确认前请核对进程名称并保存工作。

### 托盘与外观

左键单击托盘图标恢复主面板。右键单击托盘可切换窗口或退出。右键单击主面板或悬浮条，可直接调整下列设置。菜单支持方向键、Enter 和 Esc。

| 设置 | 可选项 |
| --- | --- |
| 语言 | 简体中文（默认）、English |
| 主题 | 跟随系统（默认）、浅色模式、深色模式 |
| 一直显示在前面 | 默认关闭，同时作用于两个窗口 |
| 透明度 | 滑块进度 0～100% 对应实际透明度 0～20%，菜单始终清晰 |
| 开机启动 | 不开启、正常启动或静默启动。静默模式登录后仅显示托盘图标，首次打开窗口时才开始采集和申请授权。 |

### 本地开发

先从托盘退出正在运行的版本，再从源码根目录打开 PowerShell。应用采用单实例机制，重复启动会唤起已有实例。

```powershell
node --version
rustc --version
dotnet --version
npm.cmd ci
npm.cmd run dev
```

构建脚本会自动发布采集器。只调整界面时，可以用浏览器直接打开 `src/index.html`。浏览器预览使用模拟数据，无法执行系统操作。

## 架构与数据流

```text
src/                  主面板、悬浮条、托盘菜单、翻译和样式
src-tauri/
  build.rs            发布采集器并嵌入 SHA-256 摘要
  src/lib.rs          窗口切换、采样与进程操作
  src/perf.rs         Windows 性能计数器与事件跟踪
  src/sensors.rs      硬件发现与传感器选择
  src/collector.rs    校验采集器并读取数据
  src/cleanup.rs      工作集清理和冷却时间
  src/startup.rs      当前用户的登录启动配置与迁移
  src/tray.rs         托盘图标、菜单定位与焦点处理
collector/            硬件和网络采集器、驱动安装向导
scripts/portable.ps1  Windows 便携版构建和打包
docs/images/          中英文展示图
yo-monitor.mp4        产品宣传片
```

1. 可见窗口约每秒请求一次 `get_stats`。Rust 复用上一次采样，将累计字节数换算为速率。静默启动时延迟初始化。
2. 请求管理员授权前，主程序会比对采集器与构建时记录的文件摘要。采集器通过单向本地命名管道发送传感器数据、进程编号、流量计数和运行状态。主程序忽略已过 5 秒的采集快照。
3. 传感器线程每 2 秒轮询。原生磁盘温度每 10 秒刷新，物理磁盘列表每 30 秒刷新。可用读数取决于具体硬件和驱动。
4. 下载曲线历史保留在内存中，退出后随会话结束。采集器跟踪主进程和管道连接。清理内存由普通权限的主程序执行，采集管道不接收控制命令。

## 配置与环境变量

无需配置项目专用环境变量或 `.env` 文件。WebView2 本地存储保存 `language`、`theme`、`pin` 和 `transparency`。开机启动使用 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下的 `yo-monitor` 值。使用 `--silent` 参数可直接启动到托盘。

## 常用命令与测试

以下命令均从项目根目录运行。

| 命令 | 用途 |
| --- | --- |
| `npm.cmd run dev` | 启动桌面开发版 |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib` | 运行常规 Rust 测试 |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib -- --include-ignored` | 加测真实最小化窗口的内存清理 |
| `npm.cmd run portable` | 构建便携 ZIP 并输出 SHA-256 摘要 |
| `npm.cmd run build` | 通过 Tauri 构建安装包，输出到 `src-tauri/target/release/bundle/` |

交互测试需要可用的 Windows 桌面、Python、tkinter 和 psutil。它会创建独立的子窗口，只对该测试进程执行清理。启动项测试使用临时注册表项。手动验收时，建议检查收起与展开、主题切换、托盘菜单，以及授权后温度页的真实读数。

## 发布与升级

运行 `npm.cmd run portable`，输出为 `release/yo-monitor-1.0.0-win-x64.zip`。包内包含主程序、匹配的采集器、双语说明、展示图和宣传片。发布新版本时，同步更新 npm、Cargo 的清单与锁文件、Tauri 配置和采集器项目版本。

覆盖文件前从托盘退出，保留上一版 ZIP 以便回退。在原目录升级 Desktop Monitor 时，正式版可识别匹配的旧启动命令，保留正常或静默启动模式。应用沿用原有 Tauri 数据标识以保留偏好。若要更换目录，先在旧版关闭开机启动，再从新位置重新设置。

卸载便携版前先关闭开机启动，退出后删除解压目录。PawnIO 是单独的系统驱动，仍会保留。确认其他工具无需使用后，可从 Windows 设置中卸载。

## 常见问题

| 现象 | 排查步骤 |
| --- | --- |
| 启动后没有窗口 | 检查托盘隐藏图标，左键单击图标，或不带 `--silent` 参数再次启动。 |
| 采集组件缺失或版本不匹配 | 完整解压同一个 ZIP，避免混用不同版本的可执行文件。 |
| CPU 或主机温度为短横线 | 确认已允许采集器运行并完成 PawnIO 安装。若出现**重新检测**，点击重试，按提示重启 Windows。部分硬件不提供全部读数。 |
| 进程网络列表为空 | 产生一些网络流量并等待采样。如果之前拒绝授权，重启应用并允许采集器运行。系统总速率由独立接口采集。 |
| 可用内存没有增加 | 闲置应用可能很少，或已释放过工作集。其他应用也可能同时申请内存。 |
| 发布采集器失败 | 用 `dotnet --list-sdks` 确认已安装 .NET 10，检查 NuGet 连接以及 `collector/PawnIO_setup.exe` 是否存在。 |

### 相关组件

[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) · [PawnIO](https://github.com/namazso/PawnIO) · [PawnIO Setup 2.2.0](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0) · [TraceEvent](https://github.com/microsoft/perfview)

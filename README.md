# Desktop Monitor — 桌面性能监控

Rust + Tauri 2 实现的桌面悬浮性能监控，功能对齐参考截图，视觉改为简约苹果风格：
毛玻璃面板、系统灰底色、绿 / 橙 / 红点缀（无蓝紫色），自动跟随系统深色模式。

## 功能

- **悬浮胶囊条**：RAM / CPU / DISK / NET 一行显示，点击展开为完整面板，再点收起
- **五个指标环**：RAM、CPU、磁盘、网络、温度，每秒刷新，点击环切换下方详情
- **进程详情**：按内存占用排序的进程列表（名称 / PID / CPU% / 内存），可勾选后「结束任务」（带确认弹窗）
- **网络详情**：下载 / 上传速率、最近 60 秒下载折线图、磁盘 IO 活跃进程
- **温度详情**：系统传感器温度卡片
- 无边框、透明、置顶、不占任务栏，可拖拽移动

## 运行

前置条件（Windows）：

1. [Rust](https://rustup.rs/)（stable）+ Visual Studio C++ 生成工具
2. [Node.js](https://nodejs.org/) 18+
3. WebView2 运行时（Win10/11 一般自带）

```bash
npm install
npm run dev     # 开发运行
npm run build   # 打包安装程序（产物在 src-tauri/target/release/bundle/）
```

只想先看界面效果：直接用浏览器打开 `src/index.html`，会自动使用模拟数据。

## 结构

```
src/                  前端（原生 HTML/CSS/JS，无构建步骤）
  index.html          面板结构：胶囊条 + 指标环 + 三个详情页
  styles.css          苹果风格毛玻璃样式（改配色看文件顶部变量）
  main.js             每秒 invoke 后端取数并渲染；浏览器下用模拟数据
src-tauri/
  src/lib.rs          Rust 后端：sysinfo 采集 + get_stats / kill_process 两个命令
  tauri.conf.json     窗口配置（透明 / 无边框 / 置顶）
  capabilities/       窗口权限（拖拽、改尺寸、关闭）
```

## 常见报错

- **`OleInitialize failed! RPC_E_CHANGED_MODE`**（tao 窗口创建时 panic）：
  sysinfo 在 Windows 上会初始化 COM（MTA），与窗口拖放需要的 STA 模式冲突。
  本项目已修复：窗口配置里 `"dragDropEnabled": false`，且 sysinfo 改为
  首次调用命令时在线程池懒初始化，不在主线程提前碰 COM。

## 已知限制（与截图工具的差异）

- **温度 / 风扇**：`sysinfo` 在 Windows 上通常读不到 CPU/GPU 温度和风扇转速
  （截图里的工具接了硬件传感器驱动）。温度页会显示空状态提示；
  如需真实温度，可后续接入 LibreHardwareMonitor 的数据。
- **磁盘环**显示的是容量占用率，磁盘读写速率在网络页的进程 IO 里看。
- **单进程网络流量**：Windows 下没有免驱动的公开 API，这里用进程磁盘 IO 代替展示；
  总下载 / 上传速率是真实数据。

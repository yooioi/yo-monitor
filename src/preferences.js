const translations = {
  "清理内存": "Clean memory",
  "正在清理内存…": "Cleaning memory…",
  "暂无可清理的闲置应用": "No eligible idle apps",
  "清理完成，可用内存暂无增加": "Done. No increase in available memory.",
  "清理失败，请稍后重试": "Cleanup failed. Try again later.",
  "刚刚清理过，请稍后再试": "Please wait before cleaning again.",
  "仅桌面版支持清理": "Available in the desktop app only",
  "设置": "Settings", "一直显示在前面": "Always on top", "透明度": "Transparency",
  "正在检测温度传感器…": "Detecting temperature sensors…",
  "请在 PawnIO 安装窗口中选择是否安装。": "Choose whether to install PawnIO in the setup window.",
  "已暂缓安装 PawnIO。下次启动时可重新选择。": "PawnIO setup was skipped. You can install it on the next launch.",
  "正在校验 PawnIO 安装包…": "Verifying the PawnIO installer…",
  "正在安装 PawnIO 驱动…": "Installing the PawnIO driver…",
  "正在启动 PawnIO 服务…": "Starting the PawnIO service…",
  "正在确认 CPU 温度读数…": "Checking CPU temperature readings…",
  "重启 Windows 后，重新打开监控以完成驱动安装。": "Restart Windows and reopen the app to finish setup.",
  "温度监测未能启动。请在安装窗口中重试，或重新打开应用。": "Temperature monitoring failed. Retry in the setup window or reopen the app.",
  "驱动已运行，但 CPU 暂无有效读数。请稍后再试或重启电脑。": "Driver running, but no CPU reading is available. Try again later or restart Windows.",
  "开机启动": "Start at login", "不开启": "Off", "正常启动": "Show panel", "静默启动": "Tray only",
  "内存": "RAM", "处理器": "CPU", "网络下载速率": "Download speed",
  "展开": "Expand", "收起": "Collapse", "关闭": "Close",
  "收起为悬浮条": "Switch to floating bar", "运行时间 –": "Uptime –",
  "切换为浅色模式": "Switch to light mode", "切换为深色模式": "Switch to dark mode",
  "磁盘": "Disk", "网络": "Network", "温度": "Temp",
  "内存占用排行": "Memory usage", "合计 ": "Total ", "CPU 占用排行": "CPU usage",
  "磁盘读写排行": "Disk activity", "读 / 写": "Read / Write",
  "读": "Read", "写": "Write", "网络流量排行": "Network activity", "↓ 下载 / ↑ 上传": "↓ Download / ↑ Upload",
  "正在连接网络采集器…": "Connecting to the network collector…",
  "当前没有检测到进程流量": "No network traffic detected.",
  "主机": "Board", "风扇转速": "Fan speed", "部分传感器暂无读数": "Some readings are unavailable",
  "采集器会自动更新读数。未提供数据的传感器显示为短横线。": "Readings update automatically. A dash indicates an unavailable reading.",
  "勾选进程后可结束任务": "Select processes to end",
  "结束任务": "End task", "取消": "Cancel", "确认": "Confirm", "确认？": "Confirm?",
  "退出 yo-monitor？": "Exit yo-monitor?",
  "关闭后悬浮条和面板都会退出，下次需要重新启动应用。": "The panel and floating bar will close. Reopen the app to resume monitoring.",
  "结束进程？": "End selected processes?",
  "部分进程无法结束，请检查权限": "Some processes could not be stopped. Check permissions.",
  "采集失败：": "Monitoring failed: ", "收起失败：": "Collapse failed: ",
  "主窗口不存在": "Main window unavailable", "悬浮条窗口不存在": "Floating bar unavailable",
  "采集器已断开": "Collector disconnected", "无法定位应用": "Application path unavailable",
  "缺少采集组件，请完整解压应用": "Collector missing. Extract the complete application folder.",
  "采集器读取失败": "Could not read collector data.", "采集器版本不匹配": "Collector version mismatch.",
  "采集授权未完成，重启应用可重试": "Authorization was not granted. Restart the app to try again.",
  "采集器连接超时": "The collector connection timed out.", "采集器数据格式错误": "Invalid collector data.",
  "托盘菜单": "Tray menu", "显示主窗口": "Show main window", "显示悬浮条": "Show floating bar",
  "语言": "Language", "主题": "Theme", "退出": "Exit", "返回": "Back",
  "跟随系统": "Use system", "浅色模式": "Light mode", "深色模式": "Dark mode",
  "操作未完成，请重试。": "Action failed. Try again."
};

const systemDark = matchMedia("(prefers-color-scheme: dark)");
function preference(key) {
  const value = localStorage.getItem(key);
  if (key === "pin") return value === "true";
  if (key === "transparency") return Math.max(0, Math.min(100, Number(value) || 0));
  if (key === "language") return value === "en" ? "en" : "zh";
  return ["light", "dark"].includes(value) ? value : "system";
}
function english() { return preference("language") === "en"; }
function t(text) { return english() ? translations[text] ?? text : text; }

// Capture only static labels. Live counters, process names and prompts render separately.
const labels = [];
for (const node of document.querySelectorAll("title, h1, .ring-label, .mini-stats span, #chart-label, .detail-head span:not([id]), summary, #kill-btn, #alert-cancel, .tray-panel button span, #settings-menu label span")) {
  const key = node.textContent.trim();
  if (Object.hasOwn(translations, key)) labels.push(() => node.textContent = english() ? (node.dataset.en || t(key)) : key);
}
for (const node of document.querySelectorAll("[title], [aria-label]")) {
  for (const attr of ["title", "aria-label"]) {
    const key = node.getAttribute(attr);
    if (Object.hasOwn(translations, key)) labels.push(() => node.setAttribute(attr, t(key)));
  }
}
function syncPreferences() {
  const mode = preference("theme");
  document.documentElement.dataset.theme = mode === "system" ? (systemDark.matches ? "dark" : "light") : mode;
  const transparency = (preference("transparency") / 100) * 0.20;
  document.documentElement.style.setProperty("--panel-opacity", 1 - transparency);
  document.documentElement.lang = english() ? "en" : "zh-CN";
  labels.forEach(update => update());
  window.dispatchEvent(new Event("preferences-changed"));
}
function savePreference(key, value) {
  localStorage.setItem(key, value);
  syncPreferences();
}
systemDark.addEventListener("change", syncPreferences);
window.addEventListener("storage", syncPreferences);
document.addEventListener("visibilitychange", syncPreferences);
syncPreferences();

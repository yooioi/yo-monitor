// 前端逻辑：每秒向 Rust 后端要一次数据并渲染。
// 在普通浏览器里打开（没有 Tauri）时自动用模拟数据，方便调 UI。
const tauri = window.__TAURI__;
const invoke = tauri?.core?.invoke;
const appWindow = tauri?.window?.getCurrentWindow?.();
const isMiniWindow = appWindow?.label === "mini";
if (isMiniWindow) document.body.classList.add("mini");

document.addEventListener("contextmenu", (event) => {
  event.preventDefault();
  if (invoke) invoke("context_menu").catch(console.warn);
});
if (invoke && !isMiniWindow && preference("pin")) {
  invoke("set_pinned", { enabled: true }).catch(console.warn);
}
if (invoke && isMiniWindow) {
  let timer;
  const refit = () => {
    clearTimeout(timer);
    timer = setTimeout(() => invoke("fit_mini").catch(console.warn), 150);
  };
  appWindow.onMoved(refit);
  appWindow.onScaleChanged(refit);
  window.addEventListener("resize", refit);
  document.addEventListener("visibilitychange", refit);
}

const $ = (id) => document.getElementById(id);
function updateControls() {
  const label = t(document.documentElement.dataset.theme === "dark" ? "切换为浅色模式" : "切换为深色模式");
  $("theme-btn").title = label;
  $("theme-btn").setAttribute("aria-label", label);
  $("language-btn").textContent = english() ? "中" : "EN";
  const next = english() ? "简体中文" : "English";
  $("language-btn").title = next;
  $("language-btn").setAttribute("aria-label", next);
}
$("theme-btn").addEventListener("click", () =>
  savePreference("theme", document.documentElement.dataset.theme === "dark" ? "light" : "dark"));
$("language-btn").addEventListener("click", () =>
  savePreference("language", english() ? "zh" : "en"));

const RING_C = 169.6; // 2πr (r=27)
const TABS = ["ram", "cpu", "disk", "network", "temperature"];
const selected = new Set(); // 勾选待结束的 pid
const netHistory = []; // 下载速率历史（画折线）
let latest = null;
let busy = false;
let allowClose = false; // 用户已在确认弹窗里同意关闭

/* ---------- 格式化 ---------- */
const fmtBytes = (b) => {
  if (b >= 1 << 30) return (b / (1 << 30)).toFixed(2) + " GB";
  if (b >= 1 << 20) return (b / (1 << 20)).toFixed(1) + " MB";
  if (b >= 1 << 10) return (b / (1 << 10)).toFixed(0) + " KB";
  return Math.round(b) + " B";
};
const fmtRate = (bps) => fmtBytes(bps) + "/s";
const fmtPct = (v) => Math.round(v) + "%";
const fmtUptime = (s) => {
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
  if (english()) return "Uptime " + (d ? d + "d " : "") + h + "h " + m + "m";
  return "运行时间 " + (d ? `${d} 天 ` : "") + `${h} 小时 ${m} 分`;
};
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

function setRing(id, percent) {
  const p = Math.max(0, Math.min(100, percent || 0));
  $(id).style.strokeDashoffset = RING_C * (1 - p / 100);
}

const procRow = (p, rightHtml) => `
  <li>
    <label class="proc-check"><input type="checkbox" aria-label="${esc(p.name)} (PID ${p.pid})" data-pid="${p.pid}" ${selected.has(p.pid) ? "checked" : ""} /></label>
    <span class="proc-icon">${esc(p.name.slice(0, 1))}</span>
    <span class="proc-name">${esc(p.name)}<small>PID ${p.pid}</small></span>
    <span class="proc-mem">${rightHtml}</span>
  </li>`;

const driverMessages = {
  checking: "正在检测温度传感器…",
  prompt: "请在 PawnIO 安装窗口中选择是否安装。",
  skipped: "已暂缓安装 PawnIO。下次启动时可重新选择。",
  verifying: "正在校验 PawnIO 安装包…",
  installing: "正在安装 PawnIO 驱动…",
  starting: "正在启动 PawnIO 服务…",
  probing: "正在确认 CPU 温度读数…",
  reboot: "重启 Windows 后，重新打开监控以完成驱动安装。",
  failed: "温度监测未能启动。请在安装窗口中重试，或重新打开应用。",
  noCpu: "驱动已运行，但 CPU 暂无有效读数。请稍后再试或重启电脑。"
};

/* ---------- 渲染 ---------- */
function render(s, sample = true) {
  latest = s;
  const focused = document.activeElement;
  const list = focused.closest(".proc-list");
  const active = new Set([s.topProcesses, s.topCpuProcesses, s.topDiskProcesses, s.topNetProcesses].flat().map(p => p.pid));
  for (const pid of selected) if (!active.has(pid)) selected.delete(pid);
  // 指标环
  setRing("ring-ram", s.ramPercent);   $("val-ram").textContent = fmtPct(s.ramPercent);
  setRing("ring-cpu", s.cpuPercent);   $("val-cpu").textContent = fmtPct(s.cpuPercent);
  setRing("ring-disk", s.diskPercent); $("val-disk").textContent = fmtPct(s.diskPercent);
  // 网络环：以 10 MB/s 为满格的对数刻度，小流量也能看见变化
  const netTotal = s.netDownBps + s.netUpBps;
  setRing("ring-net", Math.min(100, (Math.log10(netTotal + 1) / Math.log10(10 * 1024 * 1024)) * 100));
  $("val-net").innerHTML = fmtBytes(netTotal).replace(" ", "<br>") + "/s";
  const { cpu, gpu, board, disks, rpm } = s.temperatures;
  const sensors = [["CPU", cpu], ["GPU", gpu], [t("主机"), board],
    ...Object.entries(disks).map(([id, t]) => [`Disk ${id}`, t])];
  const valid = sensors.map(([, t]) => t).filter(Number.isFinite);
  const maxTemp = valid.length ? Math.max(...valid) : null;
  setRing("ring-temp", maxTemp ?? 0);
  $("val-temp").textContent = maxTemp == null ? "–" : Math.round(maxTemp) + "°";

  // 悬浮条
  $("mini-ram").textContent = fmtPct(s.ramPercent);
  $("mini-cpu").textContent = fmtPct(s.cpuPercent);
  $("mini-disk").textContent = fmtPct(s.diskPercent);
  $("mini-net").textContent = fmtRate(netTotal);

  $("uptime").textContent = fmtUptime(s.uptimeSecs);
  /* 内存页 */
  const topTotal = s.topProcesses.reduce((a, p) => a + p.memoryBytes, 0);
  $("proc-total").textContent = t("合计 ") + fmtBytes(topTotal);
  $("proc-list").innerHTML = s.topProcesses
    .map((p) => procRow(p, `<strong>${fmtBytes(p.memoryBytes)}</strong>`)).join("");
  updateKillBtn();

  /* CPU 页 */
  $("cpu-proc-list").innerHTML = s.topCpuProcesses
    .map((p) => procRow(p, `<strong>${p.cpuPercent.toFixed(1)}%</strong>`)).join("");

  /* 磁盘页 */
  $("disk-io-label").textContent = `${t("读")} ${fmtRate(s.diskReadBps)} / ${t("写")} ${fmtRate(s.diskWriteBps)}`;
  $("io-list").innerHTML = s.topDiskProcesses
    .map((p) => procRow(p, `${fmtBytes(p.diskReadBytes)} / ${fmtBytes(p.diskWriteBytes)}`)).join("");

  /* 网络页 */
  $("download-rate").textContent = fmtRate(s.netDownBps);
  if (sample) netHistory.push({ rate: s.netDownBps, time: new Date().toTimeString().slice(0, 8) });
  if (netHistory.length > 60) netHistory.shift();
  drawChart();
  $("net-list").innerHTML = s.topNetProcesses
    .map((p) => procRow(p, `<strong>${fmtRate(p.downBps)}</strong> / ${fmtRate(p.upBps)}`)).join("");
  if (list) list.querySelector('input[data-pid="' + focused.dataset.pid + '"]')?.focus({ preventScroll: true });
  $("net-empty").classList.toggle("hidden", s.topNetProcesses.length > 0);
  $("net-empty").textContent = s.netProcessAvailable
    ? t("当前没有检测到进程流量")
    : t(s.collectorError) || t("正在连接网络采集器…");

  /* 温度页 */
  sensors.push([t("风扇转速"), rpm, "RPM"]);
  $("temp-grid").innerHTML = sensors.map(([label, value, unit = "°C"]) => `
    <div class="temp-cell">
      <strong>${Number.isFinite(value) ? Math.round(value) : "—"}<small>${unit}</small></strong>
      <span>${esc(label)}</span>
    </div>`).join("");
  $("sensor-note").textContent = t(s.collectorError) ||
    t("采集器会自动更新读数。未提供数据的传感器显示为短横线。");
  const status = s.collectorError || (cpu == null && driverMessages[s.driverStatus]);
  $("driver-status").textContent = status ? t(status) : "";
  $("driver-status").hidden = !status;
  $("sensor-help").hidden = !!status || sensors.every(([, v]) => Number.isFinite(v));
}

let hoverX = null;
const chart = $("net-chart");
chart.addEventListener("pointermove", e => { hoverX = e.offsetX; drawChart(); });
chart.addEventListener("pointerleave", () => { hoverX = null; drawChart(); });
new ResizeObserver(drawChart).observe(chart);

function drawChart() {
  const w = chart.clientWidth, h = chart.clientHeight, count = netHistory.length;
  if (!w || !h || !count) return;
  const dpr = window.devicePixelRatio;
  const width = Math.round(w * dpr), height = Math.round(h * dpr);
  if (chart.width !== width || chart.height !== height) {
    chart.width = width;
    chart.height = height;
  }
  const ctx = chart.getContext("2d");
  ctx.setTransform(width / w, 0, 0, height / h, 0, 0);
  ctx.clearRect(0, 0, w, h);
  const dark = document.documentElement.dataset.theme === "dark";
  const accent = dark ? "#43d3db" : "#00888f";
  const muted = dark ? "#a4b5c5" : "#516974";
  const left = 12, right = w - left, top = 16, base = h - 26;
  const peak = Math.max(...netHistory.map(s => s.rate), 1024);
  const step = (right - left) / Math.max(1, count - 1);
  const points = netHistory.map(({rate}, i) => ({
    x: right - (count - 1 - i) * step, y: base - rate / peak * (base - top)
  }));
  ctx.strokeStyle = muted + "42";
  ctx.lineWidth = 1;
  ctx.setLineDash([3, 4]);
  for (let i = 0; i <= 3; i++) {
    const y = top + (base - top) * i / 3;
    ctx.beginPath(); ctx.moveTo(left, y); ctx.lineTo(right, y); ctx.stroke();
  }
  ctx.setLineDash([]);
  ctx.beginPath();
  // Harmonic slopes keep each segment monotone and preserve sampled extrema.
  const slopes = points.map(({y}, i) => {
    if (!i || i === count - 1) return 0;
    const before = y - points[i - 1].y, after = points[i + 1].y - y;
    return before * after <= 0 ? 0 : 2 * before * after / (before + after);
  });
  ctx.moveTo(points[0].x, points[0].y);
  for (let i = 1; i < count; i++) {
    const a = points[i - 1], b = points[i];
    ctx.bezierCurveTo(a.x + step / 3, a.y + slopes[i - 1] / 3,
      b.x - step / 3, b.y - slopes[i] / 3, b.x, b.y);
  }
  ctx.strokeStyle = accent;
  ctx.lineWidth = 1.8;
  ctx.stroke();
  const fill = ctx.createLinearGradient(0, top, 0, base);
  fill.addColorStop(0, accent + "50"); fill.addColorStop(1, accent + "04");
  ctx.lineTo(right, base); ctx.lineTo(points[0].x, base);
  ctx.fillStyle = fill; ctx.fill();
  const index = hoverX == null ? count - 1 :
    Math.max(0, Math.min(count - 1, Math.round((hoverX - left) / step)));
  const {x, y} = points[index];
  if (hoverX != null) {
    ctx.fillStyle = accent + "88"; ctx.fillRect(x, 7, 1, base - 7);
  }
  for (const radius of [7, 3.3]) {
    ctx.beginPath(); ctx.arc(x, y, radius, 0, Math.PI * 2);
    ctx.fillStyle = radius === 7 ? accent + "32" : accent; ctx.fill();
  }
  ctx.font = '11px "Segoe UI", sans-serif';
  ctx.fillStyle = muted;
  ctx.textAlign = "left";
  if (count > 1) ctx.fillText(netHistory[0].time, left, h - 9);
  ctx.textAlign = "right"; ctx.fillText(netHistory[count - 1].time, right, h - 9);
  if (hoverX != null) {
    ctx.textAlign = "center"; ctx.fillStyle = accent;
    ctx.fillText(netHistory[index].time + "   " + fmtRate(netHistory[index].rate), w / 2, h - 9);
  }
}

// 所有详情页的进程勾选共用一套选择状态（事件委托，列表每秒重渲染也不丢）
document.addEventListener("change", (e) => {
  const cb = e.target.closest?.(".proc-list input[type=checkbox]");
  if (!cb) return;
  cb.checked ? selected.add(+cb.dataset.pid) : selected.delete(+cb.dataset.pid);
  updateKillBtn();
});

function updateKillBtn() {
  $("kill-btn").disabled = selected.size === 0;
  $("selected-hint").textContent = selected.size
    ? english() ? selected.size + " selected" : `已选 ${selected.size} 个进程`
    : t("勾选进程后可结束任务");
}

/* ---------- 数据来源 ---------- */
async function tick() {
  if (busy || document.hidden) return;
  busy = true;
  try {
    const stats = invoke ? await invoke("get_stats", {english: english()}) : mockStats();
    if (stats) render(stats);
  } catch (e) {
    $("uptime").textContent = t("采集失败：") + t(String(e));
  } finally {
    busy = false;
  }
}

// 浏览器预览用的模拟数据
let mockT = 0;
function mockStats() {
  mockT++;
  const wave = (base, amp, speed) => base + Math.sin(mockT * speed) * amp + Math.random() * amp * 0.4;
  const GB = 1 << 30, MB = 1 << 20;
  const procs = [
    ["chrome.exe", 413], ["explorer.exe", 366], ["chrome.exe", 347],
    ["Alibaba PC Safe Service", 261], ["chrome.exe", 246],
    ["Code.exe", 198], ["WeChat.exe", 176], ["svchost.exe", 132],
  ].map(([name, mb], i) => ({
    pid: 1000 + i * 137, name,
    memoryBytes: mb * MB * wave(1, 0.03, 0.3),
    cpuPercent: Math.max(0, wave(3, 2.5, 0.5 + i * 0.1)),
    diskReadBytes: Math.random() * 300 * 1024,
    diskWriteBytes: Math.random() * 120 * 1024,
  }));
  return {
    cpuPercent: wave(23, 6, 0.45),
    topCpuProcesses: [...procs].sort((a, b) => b.cpuPercent - a.cpuPercent),
    ramPercent: wave(35, 2, 0.2),
    ramUsedBytes: 5.6 * GB, ramTotalBytes: 16 * GB, ramAvailableBytes: 10.2 * GB,
    swapUsedBytes: 0.4 * GB, swapTotalBytes: 4 * GB,
    diskPercent: Math.max(0, wave(8, 7, 0.6)),
    diskReadBps: wave(200, 180, 0.6) * 1024, diskWriteBps: wave(90, 70, 0.5) * 1024,
    topDiskProcesses: [...procs].sort((a, b) => b.diskReadBytes - a.diskReadBytes),
    netDownBps: wave(150, 110, 0.55) * 1024, netUpBps: wave(24, 18, 0.4) * 1024,
    topNetProcesses: procs.slice(0, 5).map((p, i) => ({
      pid: p.pid, name: p.name, memoryBytes: p.memoryBytes, cpuPercent: p.cpuPercent,
      downBps: wave(60, 50, 0.5 + i * 0.1) * 1024, upBps: wave(12, 9, 0.4) * 1024,
    })),
    netProcessAvailable: true,
    temperatures: { cpu: 50, gpu: 39, board: 26, disks: {0: 36, 1: 41, 2: 33}, rpm: 828 },
    topProcesses: procs, uptimeSecs: 86400 * 2 + 3600 * 7 + mockT,
  };
}

/* ---------- 确认弹窗（共用） ---------- */
let alertOnConfirm = null;
let refreshAlert;
function showAlert({ title, body, confirmText, onConfirm }) {
  refreshAlert = () => {
    $("alert-title").textContent = t(title);
    $("alert-body").textContent = typeof body === "function" ? body() : t(body);
    $("alert-confirm").textContent = t(confirmText);
  };
  refreshAlert();
  alertOnConfirm = onConfirm;
  $("alert").classList.remove("hidden");
}
$("alert-cancel").addEventListener("click", () => $("alert").classList.add("hidden"));
$("alert-confirm").addEventListener("click", () => {
  $("alert").classList.add("hidden");
  alertOnConfirm?.();
});

/* ---------- 交互 ---------- */
// 点击指标环切换到对应的详情页
document.querySelectorAll(".ring").forEach((ring) =>
  ring.addEventListener("click", () => {
    document.querySelectorAll(".ring").forEach((r) => r.classList.toggle("active", r === ring));
    $("kill-bar").classList.toggle("hidden", ring.dataset.tab === "temperature");
    TABS.forEach((tab) =>
      $("detail-" + tab).classList.toggle("hidden", tab !== ring.dataset.tab));
  }));

// 展开 / 收起：主面板与悬浮条是两个窗口，Rust 侧做显隐切换（不改尺寸）
async function setMini(mini) {
  if (!invoke) { // 浏览器预览：只切换样式
    document.body.classList.toggle("mini", mini);
    return;
  }
  try {
    await invoke("set_mini", { mini });
  } catch (e) {
    if (!mini) console.warn("展开失败", e);
    else $("uptime").textContent = t("收起失败：") + t(String(e));
  }
}
$("collapse-btn").addEventListener("click", () => setMini(true));
$("expand-btn").addEventListener("click", () => setMini(false));

// 关闭：先二次确认。按钮和系统关闭（Alt+F4 等）都走同一套确认
function confirmClose() {
  showAlert({
    title: "退出 yo-monitor？",
    body: "关闭后悬浮条和面板都会退出，下次需要重新启动应用。",
    confirmText: "关闭",
    onConfirm: async () => {
      allowClose = true;
      // 双窗口形态下只关主窗口进程不会退出（隐藏的悬浮条还在），
      // 必须让 Rust 侧整体退出；浏览器预览时退回关窗口。
      if (invoke) await invoke("quit_app");
      else if (appWindow) await appWindow.close();
    },
  });
}
$("close-btn").addEventListener("click", confirmClose);
appWindow?.onCloseRequested?.((event) => {
  if (allowClose) return;
  event.preventDefault();
  if (isMiniWindow) setMini(false);
  else confirmClose();
});

// 结束任务：先确认，再逐个调用 Rust
$("kill-btn").addEventListener("click", () => {
  const all = [
    ...(latest?.topProcesses ?? []), ...(latest?.topCpuProcesses ?? []),
    ...(latest?.topDiskProcesses ?? []), ...(latest?.topNetProcesses ?? []),
  ];
  const targets = [...selected];
  const names = [...new Map(all.filter((p) => selected.has(p.pid)).map((p) => [p.pid, p.name])).values()];
  showAlert({
    title: "结束进程？",
    body: () => english() ? "End " + targets.length + " selected (" + names.join(", ") + ")? Unsaved work may be lost." : `将结束 ${targets.length} 个进程：${names.join("、")}。未保存的数据可能丢失。`,
    confirmText: "结束任务",
    onConfirm: async () => {
      for (const pid of targets) {
        try {
          if (invoke && !await invoke("kill_process", { pid })) throw new Error();
        } catch {
          $("selected-hint").textContent = t("部分进程无法结束，请检查权限");
          continue;
        }
        selected.delete(pid);
      }
      tick();
    },
  });
});

const cleanButton = $("clean-memory");
const cleanButtons = document.querySelectorAll(".clean-button");
let press = null;
let dragged = false;
let cleaning = false;
let cleanupMessage = "";

// Wait for movement before handing control to native window dragging.
cleanButton.addEventListener("pointerdown", e => {
  if (e.button !== 0 || !e.isPrimary) return;
  press = { id: e.pointerId, x: e.clientX, y: e.clientY };
  dragged = false;
  cleanButton.setPointerCapture(e.pointerId);
});
cleanButton.addEventListener("pointermove", e => {
  if (press?.id !== e.pointerId || !(e.buttons & 1)) return;
  if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < 5) return;
  dragged = true;
  press = null;
  cleanButton.releasePointerCapture(e.pointerId);
  appWindow?.startDragging().catch(console.warn);
});
cleanButton.addEventListener("lostpointercapture", () => { press = null; });

function renderCleanup() {
  for (const button of cleanButtons) {
    if (cleaning) button.setAttribute("aria-busy", "true");
    else button.removeAttribute("aria-busy");
  }
  for (const status of [$("clean-status"), $("main-clean-status")]) renderCleanupStatus(status);
}

function renderCleanupStatus(cleanStatus) {
  cleanStatus.hidden = !cleanupMessage;
  if (typeof cleanupMessage === "number") {
    const amount = document.createElement("strong");
    amount.textContent = fmtBytes(cleanupMessage);
    cleanStatus.replaceChildren(english() ? "Available memory up by " : "可用内存增加 ", amount);
  } else {
    cleanStatus.textContent = t(cleanupMessage);
  }
}

for (const button of cleanButtons) button.addEventListener("click", cleanMemory);

async function cleanMemory(e) {
  if ((e.currentTarget === cleanButton && e.detail && dragged) || cleaning || cleanupMessage) return;
  cleaning = true;
  cleanupMessage = "正在清理内存…";
  renderCleanup();
  try {
    if (!invoke) {
      cleanupMessage = "仅桌面版支持清理";
      return;
    }
    const result = await invoke("clean_memory");
    cleanupMessage = !result.trimmed ? "暂无可清理的闲置应用" :
      result.availableGain || "清理完成，可用内存暂无增加";
  } catch (error) {
    cleanupMessage = error === "cooldown" ? "刚刚清理过，请稍后再试" : "清理失败，请稍后重试";
  } finally {
    cleaning = false;
    renderCleanup();
    setTimeout(() => {
      cleanupMessage = "";
      renderCleanup();
    }, 3000);
  }
}

function applyPreferences() {
  renderCleanup();
  updateControls();
  if (latest) render(latest, false);
  refreshAlert?.();
  if (invoke && !isMiniWindow) invoke("sync_language", {english: english()}).catch(console.warn);
}
window.addEventListener("preferences-changed", applyPreferences);
applyPreferences();
document.addEventListener("visibilitychange", tick);
tick();
setInterval(tick, 1000);

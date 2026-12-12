// 前端逻辑：每秒向 Rust 后端要一次数据并渲染。
// 在普通浏览器里打开（没有 Tauri）时自动用模拟数据，方便调 UI。
const tauri = window.__TAURI__;
const invoke = tauri?.core?.invoke;

const $ = (id) => document.getElementById(id);
const RING_C = 169.6; // 2πr (r=27)
const selected = new Set(); // 勾选待结束的 pid
const netHistory = []; // 下载速率历史（画折线）
let latest = null;
let busy = false;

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
  return "运行时间 " + (d ? `${d} 天 ` : "") + `${h} 小时 ${m} 分`;
};
const esc = (s) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

function setRing(id, percent) {
  const p = Math.max(0, Math.min(100, percent || 0));
  $(id).style.strokeDashoffset = RING_C * (1 - p / 100);
}

/* ---------- 渲染 ---------- */
function render(s) {
  latest = s;
  // 指标环
  setRing("ring-ram", s.ramPercent);   $("val-ram").textContent = fmtPct(s.ramPercent);
  setRing("ring-cpu", s.cpuPercent);   $("val-cpu").textContent = fmtPct(s.cpuPercent);
  setRing("ring-disk", s.diskPercent); $("val-disk").textContent = fmtPct(s.diskPercent);
  // 网络环：以 10 MB/s 为满格的对数刻度，小流量也能看见变化
  const netTotal = s.netDownBps + s.netUpBps;
  setRing("ring-net", Math.min(100, (Math.log10(netTotal + 1) / Math.log10(10 * 1024 * 1024)) * 100));
  $("val-net").innerHTML = fmtBytes(netTotal).replace(" ", "<br>") + "/s";
  const maxTemp = s.temperatures.length ? Math.max(...s.temperatures.map((t) => t.celsius)) : null;
  setRing("ring-temp", maxTemp ?? 0);
  $("val-temp").textContent = maxTemp == null ? "–" : Math.round(maxTemp) + "°";

  // 悬浮条
  $("mini-ram").textContent = fmtPct(s.ramPercent);
  $("mini-cpu").textContent = fmtPct(s.cpuPercent);
  $("mini-disk").textContent = fmtPct(s.diskPercent);
  $("mini-net").textContent = fmtRate(netTotal);

  $("uptime").textContent = fmtUptime(s.uptimeSecs);
  $("summary").textContent =
    `内存 ${fmtBytes(s.ramUsedBytes)} / ${fmtBytes(s.ramTotalBytes)}` +
    ` · 磁盘 ${fmtBytes(s.diskUsedBytes)} / ${fmtBytes(s.diskTotalBytes)}` +
    ` · ↓${fmtRate(s.netDownBps)} ↑${fmtRate(s.netUpBps)}`;

  // 进程列表（按内存）
  const topTotal = s.topProcesses.reduce((a, p) => a + p.memoryBytes, 0);
  $("proc-total").textContent = "合计 " + fmtBytes(topTotal);
  $("proc-list").innerHTML = s.topProcesses.map((p) => `
    <li>
      <input type="checkbox" data-pid="${p.pid}" ${selected.has(p.pid) ? "checked" : ""} />
      <span class="proc-icon">${esc(p.name.slice(0, 1))}</span>
      <span class="proc-name">${esc(p.name)}<small>PID ${p.pid} · CPU ${p.cpuPercent.toFixed(1)}%</small></span>
      <span class="proc-mem"><strong>${fmtBytes(p.memoryBytes)}</strong></span>
    </li>`).join("");
  document.querySelectorAll("#proc-list input").forEach((cb) =>
    cb.addEventListener("change", () => {
      cb.checked ? selected.add(+cb.dataset.pid) : selected.delete(+cb.dataset.pid);
      updateKillBtn();
    }));
  updateKillBtn();

  // 网络详情
  $("net-down").textContent = fmtRate(s.netDownBps);
  $("net-up").textContent = fmtRate(s.netUpBps);
  netHistory.push(s.netDownBps);
  if (netHistory.length > 60) netHistory.shift();
  drawChart();
  const ioTop = [...s.topProcesses]
    .sort((a, b) => b.diskReadBytes + b.diskWriteBytes - (a.diskReadBytes + a.diskWriteBytes))
    .slice(0, 5);
  $("io-list").innerHTML = ioTop.map((p) => `
    <li>
      <span class="proc-icon">${esc(p.name.slice(0, 1))}</span>
      <span class="proc-name">${esc(p.name)}</span>
      <span class="proc-mem">${fmtBytes(p.diskReadBytes)} / ${fmtBytes(p.diskWriteBytes)}</span>
    </li>`).join("");

  // 温度详情
  $("temp-grid").innerHTML = s.temperatures.map((t) => `
    <div class="temp-card">
      <strong>${Math.round(t.celsius)}<small>°C</small></strong>
      <span>${esc(t.label)}</span>
    </div>`).join("");
  $("temp-empty").classList.toggle("hidden", s.temperatures.length > 0);
}

function drawChart() {
  const cv = $("net-chart"), ctx = cv.getContext("2d");
  const { width: w, height: h } = cv;
  ctx.clearRect(0, 0, w, h);
  if (netHistory.length < 2) return;
  const max = Math.max(...netHistory, 1024) * 1.15;
  const step = w / 59;
  ctx.beginPath();
  netHistory.forEach((v, i) => {
    const x = i * step, y = h - (v / max) * (h - 16) - 6;
    i ? ctx.lineTo(x, y) : ctx.moveTo(x, y);
  });
  ctx.strokeStyle = "#34c759"; ctx.lineWidth = 3; ctx.lineJoin = "round"; ctx.stroke();
  ctx.lineTo((netHistory.length - 1) * step, h); ctx.lineTo(0, h); ctx.closePath();
  ctx.fillStyle = "rgba(52,199,89,.14)"; ctx.fill();
}

function updateKillBtn() {
  $("kill-btn").disabled = selected.size === 0;
  $("selected-hint").textContent = selected.size
    ? `已选 ${selected.size} 个进程`
    : "勾选进程后可结束任务";
}

/* ---------- 数据来源 ---------- */
async function tick() {
  if (busy) return;
  busy = true;
  try {
    render(invoke ? await invoke("get_stats") : mockStats());
  } catch (e) {
    $("summary").textContent = "采集失败：" + e;
  } finally {
    busy = false;
  }
}

// 浏览器预览用的模拟数据（数值贴近你的截图）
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
    cpuPercent: wave(23, 6, 0.45), ramPercent: wave(35, 2, 0.2),
    ramUsedBytes: 5.6 * GB, ramTotalBytes: 16 * GB,
    diskPercent: 62, diskUsedBytes: 318 * GB, diskTotalBytes: 512 * GB,
    diskReadBps: wave(200, 180, 0.6) * 1024, diskWriteBps: wave(90, 70, 0.5) * 1024,
    netDownBps: wave(150, 110, 0.55) * 1024, netUpBps: wave(24, 18, 0.4) * 1024,
    temperatures: [
      { label: "CPU", celsius: wave(71, 3, 0.3) },
      { label: "GPU", celsius: wave(56, 2, 0.25) },
      { label: "主机", celsius: wave(70, 3, 0.28) },
      { label: "Disk", celsius: wave(42, 1, 0.15) },
    ],
    topProcesses: procs, uptimeSecs: 86400 * 2 + 3600 * 7 + mockT,
  };
}

/* ---------- 交互 ---------- */
// 点击指标环切换详情
document.querySelectorAll(".ring").forEach((ring) =>
  ring.addEventListener("click", () => {
    document.querySelectorAll(".ring").forEach((r) => r.classList.toggle("active", r === ring));
    ["processes", "network", "temperature"].forEach((tab) =>
      $("detail-" + tab).classList.toggle("hidden", tab !== ring.dataset.tab));
  }));

// 展开 / 收起：同步调整 Tauri 窗口尺寸
async function setMini(mini) {
  const win = tauri?.window?.getCurrentWindow?.();
  const LogicalSize = tauri?.dpi?.LogicalSize;
  if (mini) {
    document.body.classList.add("mini");
    if (win && LogicalSize) await win.setSize(new LogicalSize(380, 64));
  } else {
    if (win && LogicalSize) await win.setSize(new LogicalSize(400, 604));
    document.body.classList.remove("mini");
  }
}
$("collapse-btn").addEventListener("click", () => setMini(true));
$("expand-btn").addEventListener("click", () => setMini(false));
$("close-btn").addEventListener("click", () => tauri?.window?.getCurrentWindow?.().close());

// 结束任务：先确认，再逐个调用 Rust
$("kill-btn").addEventListener("click", () => {
  const names = (latest?.topProcesses ?? [])
    .filter((p) => selected.has(p.pid)).map((p) => p.name);
  $("alert-body").textContent = `将结束 ${selected.size} 个进程：${names.join("、")}。未保存的数据可能丢失。`;
  $("alert").classList.remove("hidden");
});
$("alert-cancel").addEventListener("click", () => $("alert").classList.add("hidden"));
$("alert-confirm").addEventListener("click", async () => {
  $("alert").classList.add("hidden");
  for (const pid of [...selected]) {
    try { if (invoke) await invoke("kill_process", { pid }); } catch (e) { console.warn(e); }
    selected.delete(pid);
  }
  tick();
});

tick();
setInterval(tick, 1000);

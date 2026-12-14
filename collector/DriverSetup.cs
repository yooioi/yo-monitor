using System.Diagnostics;
using System.Security.Cryptography;
using System.ServiceProcess;
using Microsoft.Win32;
using LibreComputer = LibreHardwareMonitor.Hardware.Computer;

// Hardware access starts only after the driver service is running. The network
// sampler and the pipe remain alive while the user chooses or retries setup.
internal sealed class DriverSetup : Form
{
    private const string ExpectedHash = "1F519A22E47187F70A1379A48CA604981C4FCF694F4E65B734AAA74A9FBA3032";
    private readonly bool english;
    private readonly CancellationToken stop;
    private readonly Label heading = new() { AutoSize = false };
    private readonly Label detail = new() { AutoSize = false };
    private readonly ProgressBar progress = new() { Maximum = 4 };
    private readonly Button confirm = new();
    private readonly Button later = new();
    private bool busy;
    private bool installedThisRun;
    private CancellationTokenRegistration cancelDialog;
    private LibreComputer? computer;
    private string T(string zh, string en) => english ? en : zh;

    private static bool Installed()
    {
        using var key = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Services\PawnIO");
        return key != null;
    }

    private static void StartDriver()
    {
        using var service = new ServiceController("PawnIO");
        if (service.Status == ServiceControllerStatus.Stopped) service.Start();
        service.WaitForStatus(ServiceControllerStatus.Running, TimeSpan.FromSeconds(15));
    }

    public static LibreComputer? Connect(bool english, CancellationToken stop)
    {
        bool existing = Installed();
        if (existing) {
            try {
                StartDriver();
                var pc = Probe(stop, out var cpu);
                if (pc != null && cpu.HasValue) {
                    Program.driver = "ready";
                    return pc;
                }
                // Keep working board/fan sensors on CPUs with no exposed temperature.
                if (pc != null) {
                    Program.driver = "noCpu";
                    return pc;
                }
            } catch (OperationCanceledException) { throw; }
            catch (Exception) { /* Offer a visible repair instead of losing the sampling task. */ }
        }
        stop.ThrowIfCancellationRequested();
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
        Application.EnableVisualStyles();
        using var dialog = new DriverSetup(english, stop, existing);
        try { dialog.ShowDialog(); }
        finally { dialog.UnregisterCancellation(); }
        return dialog.computer;
    }

    private static LibreComputer? Probe(CancellationToken stop, out float? cpu)
    {
        cpu = null;
        for (int attempt = 0; attempt < 3; attempt++) {
            stop.ThrowIfCancellationRequested();
            var pc = new LibreComputer { IsCpuEnabled = true, IsMotherboardEnabled = true };
            bool keep = false;
            try {
                pc.Open();
                for (int i = 0; i < 4; i++) {
                    stop.ThrowIfCancellationRequested();
                    cpu = Program.Publish(pc);
                    if (cpu.HasValue) { keep = true; return pc; }
                    if (stop.WaitHandle.WaitOne(750)) stop.ThrowIfCancellationRequested();
                }
                if (attempt == 2) { keep = true; return pc; }
            } catch (Exception e) when (e is not OperationCanceledException && attempt < 2) {
                stop.WaitHandle.WaitOne(750);
            } finally { if (!keep) pc.Close(); }
        }
        return null;
    }

    internal DriverSetup(bool english, CancellationToken stop, bool repair)
    {
        this.english = english;
        this.stop = stop;
        Program.driver = "prompt";
        Text = T("yo-monitor · 温度监测", "yo-monitor · Temperature sensors");
        Font = new Font("Segoe UI", 10);
        AutoScaleDimensions = new SizeF(96, 96);
        AutoScaleMode = AutoScaleMode.Dpi;
        ClientSize = new Size(472, 246);
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = MinimizeBox = false;
        StartPosition = FormStartPosition.CenterScreen;
        BackColor = Color.White;
        heading.SetBounds(24, 22, 424, 33);
        heading.Font = new Font(Font.FontFamily, 14, FontStyle.Bold);
        heading.Text = repair ? T("检查 PawnIO 驱动", "Check the PawnIO driver") :
            T("开启 CPU 和主板温度监测", "Enable CPU and board temperatures");
        detail.SetBounds(25, 65, 420, 82);
        detail.AutoEllipsis = true;
        detail.ForeColor = Color.FromArgb(62, 75, 85);
        detail.Text = repair ? T("驱动或传感器初始化失败。可使用内置安装包修复 PawnIO 并重新检测。", "The driver or sensors could not start. Repair PawnIO and check again.") :
            T("需要安装 PawnIO 2.2.0 系统驱动。安装包已内置，无需联网。安装后将自动检测 CPU 温度。选择稍后安装仍可查看其他指标。",
              "CPU and board readings require the PawnIO 2.2.0 system driver. The installer is included and works offline. Other metrics remain available if you skip this step.");
        progress.SetBounds(26, 151, 420, 7);
        progress.Visible = false;
        later.SetBounds(196, 188, 114, 36);
        later.Text = T("稍后", "Later");
        later.Click += (_, _) => Close();
        confirm.SetBounds(320, 188, 126, 36);
        confirm.Text = repair ? T("修复并检测", "Repair") : T("安装并检测", "Install");
        confirm.FlatStyle = FlatStyle.Flat;
        confirm.FlatAppearance.BorderSize = 0;
        confirm.ForeColor = Color.White;
        confirm.BackColor = Color.FromArgb(9, 118, 98);
        confirm.Click += async (_, _) => { if (Program.driver == "ready") Close(); else await RunSetup(); };
        Controls.AddRange([heading, detail, progress, later, confirm]);
        FormClosing += (_, e) => {
            if (busy && !stop.IsCancellationRequested) e.Cancel = true;
            else if (Program.driver == "prompt") Program.driver = "skipped";
        };
        Shown += (_, _) => {
            Activate();
            cancelDialog = stop.Register(() => {
                try { if (IsHandleCreated) BeginInvoke(Close); }
                catch (InvalidOperationException) { /* Already closed. */ }
            });
        };
    }

    private void UnregisterCancellation() => cancelDialog.Dispose();

    private void ShowStage(int step, string title, string text)
    {
        heading.Text = title;
        detail.Text = text;
        progress.Visible = true;
        progress.Value = step;
    }

    private async Task RunSetup()
    {
        if (busy) return;
        busy = true;
        later.Enabled = confirm.Enabled = false;
        confirm.Text = T("请稍候…", "Working…");
        var path = Path.Combine(Path.GetTempPath(), $"PawnIO-{Guid.NewGuid():N}.exe");
        string error = T("安装包校验失败，请重新获取完整应用。","Installer verification failed. Get a fresh copy of the app.");
        try {
            if (!installedThisRun) {
                Program.driver = "verifying";
                ShowStage(0,T("正在校验安装包", "Verifying installer"),"PawnIO 2.2.0  ·  SHA-256");
                await using (var source = typeof(DriverSetup).Assembly.GetManifestResourceStream("PawnIO_setup.exe")!)
                await using (var file = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                    await source.CopyToAsync(file, stop);
                using var locked = File.Open(path, FileMode.Open, FileAccess.Read, FileShare.Read);
                if (Convert.ToHexString(await SHA256.HashDataAsync(locked, stop)) != ExpectedHash)
                    throw new InvalidDataException();
                stop.ThrowIfCancellationRequested();
                Program.driver = "installing";
                ShowStage(1,T("正在安装 PawnIO", "Installing PawnIO"),T("安装包校验通过。正在等待 Windows 完成驱动安装…","Installer verified. Waiting for Windows to finish driver installation…"));
                error = T("安装失败，请检查系统的驱动安装限制后重试。","Installation failed. Check Windows driver installation restrictions and retry.");
                using var process = Process.Start(new ProcessStartInfo(path,"-install -silent") {UseShellExecute=false})!;
                using var timeout = CancellationTokenSource.CreateLinkedTokenSource(stop);
                timeout.CancelAfter(TimeSpan.FromMinutes(2));
                await process.WaitForExitAsync(timeout.Token);
                if (process.ExitCode is 3010 or 1641) {
                    Program.driver = "reboot";
                    ShowStage(2,T("需要重启 Windows","Restart Windows"),T("请重启电脑，随后重新打开监控以完成检测。","Restart Windows and reopen yo-monitor to finish detection."));
                    later.Enabled=true;
                    later.Text=T("关闭","Close");
                    confirm.Visible=false;
                    return;
                }
                if (process.ExitCode != 0) throw new IOException($"PawnIO: {process.ExitCode}");
                installedThisRun = true;
            }
            Program.driver = "starting";
            ShowStage(2,T("正在启动驱动","Starting driver"),T("正在确认 PawnIO 服务是否运行。","Checking the PawnIO service state."));
            error = T("驱动未运行。请重试，若仍失败请重启 Windows。","Driver not running. Retry or restart Windows.");
            await Task.Run(StartDriver, stop);
            Program.driver = "probing";
            ShowStage(3,T("正在检测 CPU 温度","Checking CPU temperature"),T("驱动已运行。正在重新识别传感器并等待有效读数…","Driver running. Scanning sensors and waiting for a valid reading…"));
            error = T("驱动已运行，但传感器未能初始化。","Driver running, but the sensors failed to initialize.");
            computer?.Close();
            computer = null;
            float? cpu = null;
            computer = await Task.Run(() => Probe(stop,out cpu),stop);
            if (cpu.HasValue) {
                Program.driver = "ready";
                ShowStage(4,T("温度监测已开启","Temperature monitoring is ready"),
                    T($"CPU 当前温度 {cpu:F0} °C。实时读数已同步到温度面板。",$"CPU temperature: {cpu:F0} °C. Live readings are now available."));
                confirm.Text = T("完成","Done");
                confirm.Enabled = true;
                later.Visible=false;
                busy = false;
                var autoClose = new System.Windows.Forms.Timer { Interval = 2500 };
                autoClose.Tick += (_, _) => Close();
                FormClosed += (_, _) => autoClose.Dispose();
                autoClose.Start();
            } else {
                Program.driver="noCpu";
                ShowStage(3,T("未检测到 CPU 温度","No CPU temperature detected"),
                    T("PawnIO 正在运行，但 CPU 暂无有效读数。请重新检测，或重启电脑后再试。部分硬件不提供此读数。",
                      "PawnIO is running. Try scanning again or restart Windows. Some hardware does not expose CPU readings."));
                Retry();
            }
        } catch (OperationCanceledException) when (stop.IsCancellationRequested) { Close(); }
        catch (Exception ex) {
            Program.driver="failed";
            if (ex is OperationCanceledException) error=T("安装超时，请等待安装程序结束后重试。","Installation timed out. Wait for setup to exit before retrying.");
            heading.Text=T("温度监测尚未开启","Temperature monitoring is not ready");
            detail.Text=error + Environment.NewLine + ex.Message;
            Retry();
        } finally {
            busy = false;
            try { File.Delete(path); } catch (IOException) {} catch (UnauthorizedAccessException) {}
        }
    }

    private void Retry()
    {
        confirm.Text = installedThisRun ? T("重新检测","Rescan") : T("重试","Retry");
        later.Enabled = confirm.Enabled = true;
        later.Text=T("关闭","Close");
    }
}

using System.Diagnostics;
using System.IO.Pipes;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Text.Json;
using LibreComputer = LibreHardwareMonitor.Hardware.Computer;
using LibreHardwareMonitor.Hardware;
using Microsoft.Diagnostics.Tracing.Session;

internal static class Program
{
    static readonly Guid Network = new("7dd42a49-5329-4832-8dfd-43d979153a88");
    static readonly Dictionary<uint,long[]> Traffic = new();
    static volatile bool listening;
    static bool english;
    internal static volatile string driver = "checking";
    static volatile Sensor[] sensors = [];
    static long lastRead;
    record Sensor(string Identifier, string Name, string SensorType, float Value);

    static void Read(IHardware h, List<Sensor> values)
    {
        try {
            h.Update();
            foreach(var s in h.Sensors)
                if ((s.SensorType is SensorType.Temperature or SensorType.Fan) &&
                    s.Value is float v && float.IsFinite(v))
                    values.Add(new(s.Identifier.ToString(),s.Name,s.SensorType.ToString(),v));
        } catch (Exception) { /* Other chips can still provide usable readings. */ }
        foreach(var child in h.SubHardware) Read(child, values);
    }

    // Use the same sample for the setup confirmation and the dashboard.
    internal static float? Publish(LibreComputer pc)
    {
        List<Sensor> values = [];
        foreach (var h in pc.Hardware) Read(h, values);
        sensors = values.ToArray();
        Interlocked.Exchange(ref lastRead, Environment.TickCount64);
        return values.Where(s => s.SensorType == "Temperature" && s.Value is > 0 and < 150 &&
                    s.Identifier.Contains("cpu", StringComparison.OrdinalIgnoreCase))
            .OrderByDescending(s => s.Name.Contains("Package") || s.Name.Contains("Tctl"))
            .ThenByDescending(s => s.Value).Select(s => (float?)s.Value).FirstOrDefault();
    }

    static void SampleHardware(CancellationToken stop)
    {
        LibreComputer? pc = null;
        try {
            pc = DriverSetup.Connect(english, stop);
            if (pc == null) return;
            while (!stop.WaitHandle.WaitOne(2000)) {
                driver = Publish(pc).HasValue ? "ready" : "noCpu";
            }
        } catch (OperationCanceledException) { }
        catch (Exception) { driver = "failed"; }
        finally { pc?.Close(); }
    }

    static Task StartHardware(CancellationToken stop)
    {
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var thread = new Thread(() => {
            try { SampleHardware(stop); }
            finally { done.TrySetResult(); }
        }) { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        return done.Task;
    }

    static void Listen(CancellationToken stop)
    {
        using var session = new TraceEventSession($"yo-monitor-{Environment.ProcessId}");
        using var registration = stop.Register(()=>session.Stop());
        session.Source.AllEvents += e => {
            if(e.ProviderGuid!=Network || e.EventDataLength<8) return;
            int slot = (int)e.ID switch { 10 or 26 or 42 or 58 => 1, 11 or 27 or 43 or 59 => 0, _ => -1 };
            if(slot<0) return;
            // All eight Windows manifest events start with UInt32 PID and UInt32 size.
            var payload=e.EventData();
            uint pid=BitConverter.ToUInt32(payload,0);
            if(pid==0) return;
            lock(Traffic) {
                if(!Traffic.TryGetValue(pid,out var counts)) Traffic[pid]=counts=new long[2];
                counts[slot]+=BitConverter.ToUInt32(payload,4);
            }
        };
        try {
            session.EnableProvider(Network);
            listening=true;
            session.Source.Process();
        } finally { listening=false; }
    }

    static async Task Main(string[] args)
    {
        if(args.Length!=2 || !int.TryParse(args[0],out var pid) || pid<=0) return;
        english=args[1]=="en";
        try {
            using var owner=Process.GetProcessById(pid);
            var acl = new PipeSecurity();
            acl.AddAccessRule(new PipeAccessRule(WindowsIdentity.GetCurrent().User!, PipeAccessRights.Read, AccessControlType.Allow));
            using var pipe=NamedPipeServerStreamAcl.Create($"yo-monitor-{pid}",PipeDirection.Out,1,
                PipeTransmissionMode.Byte,PipeOptions.Asynchronous, 0, 0, acl);
            using var timeout=new CancellationTokenSource(TimeSpan.FromSeconds(20));
            await pipe.WaitForConnectionAsync(timeout.Token);
            using var stop=new CancellationTokenSource();
            var hw=StartHardware(stop.Token);
            var net=Task.Run(()=>Listen(stop.Token));
            try {
                using var output=new StreamWriter(pipe,new UTF8Encoding(false)){AutoFlush=true};
                var watch=Stopwatch.StartNew();
                while(!owner.HasExited) {
                    await Task.Delay(1000);
                    Dictionary<uint,long[]> bytes;
                    lock(Traffic) { bytes=new(Traffic); Traffic.Clear(); }
                    var seconds=watch.Elapsed.TotalSeconds;
                    watch.Restart();
                    var rows=Environment.TickCount64-Interlocked.Read(ref lastRead)<7000 ? sensors : [];
                    await output.WriteLineAsync(JsonSerializer.Serialize(new {rows,bytes,seconds,listening,driver}));
                }
            } finally {
                stop.Cancel();
                await Task.WhenAll(hw,net).WaitAsync(TimeSpan.FromSeconds(4));
            }
        } catch (Exception) { /* Owner closed or pipe disconnected. */ }
    }
}

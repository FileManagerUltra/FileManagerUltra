# DEBUG BRANCH, never merge. Watches a process from outside, so its timing stays its own, and
# tells which threads were still alive when it ended: their names, where they started, and how
# they ended (a thread cut off by the end of the process gets the process's exit code).
param([string]$Exe = "", [int]$Minutes = 25, [int]$Crashes = 4)

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class ExitWatch {
    [DllImport("kernel32.dll")] static extern IntPtr OpenThread(uint access, bool inherit, uint id);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeThread(IntPtr h, out uint code);
    [DllImport("kernel32.dll")] static extern bool GetThreadTimes(IntPtr h, out long created, out long exited, out long kernel, out long user);
    [DllImport("kernel32.dll")] static extern int GetThreadDescription(IntPtr h, out IntPtr text);
    [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr p);
    [DllImport("ntdll.dll")] static extern int NtQueryInformationThread(IntPtr h, int what, out IntPtr value, int size, IntPtr len);

    class Seen { public IntPtr Handle; public string Name = ""; public long Start; }
    class Mod { public string Name; public long From, To; }

    static string NameOf(IntPtr h) {
        IntPtr p;
        if (GetThreadDescription(h, out p) < 0 || p == IntPtr.Zero) return "";
        string s = Marshal.PtrToStringUni(p);
        LocalFree(p);
        return s ?? "";
    }

    public static uint Run(string exe, string[] args, int timeoutMs, bool full, StringBuilder report) {
        var info = new ProcessStartInfo(exe) { UseShellExecute = false, RedirectStandardOutput = true, RedirectStandardError = true };
        foreach (var a in args) info.ArgumentList.Add(a);
        var text = new List<string>();
        var threads = new Dictionary<int, Seen>();
        var mods = new List<Mod>();
        using (var p = new Process { StartInfo = info }) {
            DataReceivedEventHandler keep = (o, e) => { if (e.Data != null) lock (text) text.Add(e.Data); };
            p.OutputDataReceived += keep; p.ErrorDataReceived += keep;
            var clock = Stopwatch.StartNew();
            p.Start(); p.BeginOutputReadLine(); p.BeginErrorReadLine();
            IntPtr hold = p.Handle;
            long nextMods = 0;
            bool killed = false;
            while (!p.WaitForExit(5)) {
                try {
                    using (var q = Process.GetProcessById(p.Id)) {
                        foreach (ProcessThread t in q.Threads) {
                            Seen s;
                            if (!threads.TryGetValue(t.Id, out s)) {
                                IntPtr h = OpenThread(0x0840, false, (uint)t.Id);
                                if (h == IntPtr.Zero) continue;
                                s = new Seen { Handle = h };
                                IntPtr at;
                                if (NtQueryInformationThread(h, 9, out at, IntPtr.Size, IntPtr.Zero) >= 0) s.Start = at.ToInt64();
                                threads[t.Id] = s;
                            }
                            if (s.Name == "") s.Name = NameOf(s.Handle);
                        }
                        if (clock.ElapsedMilliseconds >= nextMods) {
                            nextMods = clock.ElapsedMilliseconds + 1000;
                            var now = new List<Mod>();
                            foreach (ProcessModule m in q.Modules)
                                now.Add(new Mod { Name = m.ModuleName, From = m.BaseAddress.ToInt64(), To = m.BaseAddress.ToInt64() + m.ModuleMemorySize });
                            mods = now;
                        }
                    }
                } catch (Exception) { }
                if (clock.ElapsedMilliseconds > timeoutMs) {
                    killed = true;
                    try { p.Kill(true); } catch (Exception) { }
                    p.WaitForExit(10000);
                    break;
                }
            }
            uint code = p.HasExited ? unchecked((uint)p.ExitCode) : 0xffffffff;
            long end = p.HasExited ? p.ExitTime.ToFileTimeUtc() : DateTime.UtcNow.ToFileTimeUtc();
            Thread.Sleep(100);
            bool bad = code != 0 || killed;
            report.AppendFormat("exit 0x{0:X8} after {1:F1} s{2}, {3} threads seen\n", code, clock.ElapsedMilliseconds / 1000.0, killed ? " (KILLED, still there)" : "", threads.Count);
            var lines = new List<KeyValuePair<double, string>>();
            foreach (var t in threads) {
                long c, x, k, u; uint tc;
                GetThreadTimes(t.Value.Handle, out c, out x, out k, out u);
                GetExitCodeThread(t.Value.Handle, out tc);
                CloseHandle(t.Value.Handle);
                double before = x == 0 ? 0 : (end - x) / 10000.0;
                if (before > (bad || full ? 1000 : 50)) continue;
                var m = mods.FirstOrDefault(y => t.Value.Start >= y.From && t.Value.Start < y.To);
                string from = m == null ? "?" : m.Name + "+0x" + (t.Value.Start - m.From).ToString("x");
                lines.Add(new KeyValuePair<double, string>(before, string.Format("  {0,8:F1} ms before the end  code 0x{1:X8}  age {2,8:F0} ms  cpu {3,6:F0} ms  {4,-28} {5}",
                    before, tc, (end - c) / 10000.0, (k + u) / 10000.0, t.Value.Name == "" ? "(no name)" : t.Value.Name, from)));
            }
            foreach (var l in lines.OrderByDescending(y => y.Key)) report.Append(l.Value).Append('\n');
            if (bad) {
                lock (text) foreach (var l in text.Skip(Math.Max(0, text.Count - 25))) report.Append("  | ").Append(l.Length > 400 ? l.Substring(0, 400) : l).Append('\n');
                report.Append("  modules: ").Append(string.Join(" ", mods.Select(y => y.Name))).Append('\n');
            }
            return code;
        }
    }

    // `jobs` run at the same time; returns how many ended badly.
    public static int Round(string exe, string[][] jobs, int timeoutMs, bool full) {
        var reports = jobs.Select(j => new StringBuilder()).ToArray();
        var codes = new uint[jobs.Length];
        var ts = new List<Thread>();
        for (int i = 0; i < jobs.Length; i++) {
            int n = i;
            var t = new Thread(() => {
                try { codes[n] = Run(exe, jobs[n], timeoutMs, full, reports[n]); }
                catch (Exception e) { codes[n] = 1; reports[n].Append("WATCHER FAILED: ").Append(e).Append('\n'); }
            });
            t.Start(); ts.Add(t);
        }
        foreach (var t in ts) t.Join();
        for (int i = 0; i < jobs.Length; i++) {
            Console.WriteLine((codes[i] == 0 ? "ok    " : "BAD   ") + string.Join(" ", jobs[i]));
            Console.WriteLine(reports[i]);
        }
        Console.Out.Flush();
        return codes.Count(c => c != 0);
    }
}
'@

if (-not $Exe) {
    # A trial on something small, before the long build.
    $bad = [ExitWatch]::Round("$env:SystemRoot\System32\cmd.exe", @(, @("/c", "ping -n 3 127.0.0.1 & exit 7")), 20000, $true)
    if ($bad -ne 1) { "the watcher does not work"; exit 1 }
    exit 0
}

$a = @("--exact", "commands::tests::every_command_survives_hostile_params", "--nocapture")
$b = @("--exact", "commands::tests::commands_never_panic_on_garbage_params_even_without_caps", "--nocapture")
$from = Get-Date; $end = $from.AddMinutes($Minutes); $bad = 0; $runs = 0
while ((Get-Date) -lt $end -and $bad -lt $Crashes) {
    $bad += [ExitWatch]::Round($Exe, @($a, $b, $a, $b), 300000, ($runs -eq 0))
    $runs += 4
}
"$runs runs, $bad ended badly"
"==== What Windows logged"
Get-WinEvent -FilterHashtable @{ LogName = "Application"; StartTime = $from } -ErrorAction SilentlyContinue |
    Where-Object { $_.ProviderName -in "Application Error", "Windows Error Reporting", "Application Hang" } |
    Select-Object -First 12 | ForEach-Object { "$($_.TimeCreated) $($_.ProviderName) $($_.Id)"; $_.Message }
exit 0

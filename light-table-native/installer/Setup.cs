using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography.X509Certificates;
using System.Security.Principal;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

internal static class SetupProgram
{
    internal const string AppName = "LIGHT TABLE";
    internal const string AppTitle = "LIGHT TABLE 检片台";
    internal static readonly string AppVersion = ResolveVersion();
    internal const string Publisher = "Caspian";
    internal const string RegPath = @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\LightTable";

    internal static string TargetDir;
    internal static bool DirSpecified;
    internal static bool Silent;
    internal static bool NoCert;
    internal static bool NoDesktop;
    internal static bool NoLaunch;
    internal static string LogPath;

    private static string ResolveVersion()
    {
        try
        {
            Version v = Assembly.GetExecutingAssembly().GetName().Version;
            if (v != null && (v.Major > 0 || v.Minor > 0))
                return v.Major + "." + v.Minor + "." + Math.Max(0, v.Build);
        }
        catch { }
        return "2.0.1";
    }

    [DllImport("user32.dll")]
    private static extern bool SetProcessDPIAware();

    [STAThread]
    internal static void Main(string[] args)
    {
        try { SetProcessDPIAware(); } catch { }
        ParseArgs(args);

        // 默认安装到当前用户目录（%LOCALAPPDATA%\Programs\LIGHT TABLE），无需管理员权限，不弹 UAC 提权窗
        if (!DirSpecified)
        {
            string prev = Installer.PreviousNativeInstallDir();
            if (!string.IsNullOrEmpty(prev) &&
                Installer.IsSafeDirectoryToClean(prev) &&
                (IsAdmin() || !Installer.RequiresAdminForPath(prev)))
            {
                TargetDir = prev;
            }
            else
            {
                TargetDir = DefaultDir();
            }
        }

        if (Silent)
        {
            try
            {
                SilentLog("开始安装 " + AppTitle + " v" + AppVersion + " 到 " + TargetDir);
                if (IsAppRunning())
                {
                    SilentLog("检测到旧版或正在运行的 LIGHT TABLE，正在关闭…");
                    if (!KillRunningApp())
                        throw new Exception("LIGHT TABLE 正在运行且无法自动关闭，请先手动退出后再安装。");
                }
                Installer.CleanAllLegacyAndOldFiles(TargetDir, SilentLog);
                Installer.ExtractAll(TargetDir, SilentLog, null);
                if (!NoCert) Installer.ImportCaspianCertificate(IsAdmin(), SilentLog);
                Installer.WriteRegistry(TargetDir, IsAdmin());
                if (!NoDesktop) Installer.CreateDesktopShortcut(TargetDir);
                Installer.CreateStartMenuShortcut(TargetDir);
                SilentLog("安装完成：" + Path.Combine(TargetDir, "LightTable.exe"));
                if (!NoLaunch) Installer.Launch(TargetDir);
                Environment.Exit(0);
            }
            catch (Exception ex)
            {
                SilentLog("安装失败：" + ex.Message);
                Environment.Exit(1);
            }
        }

        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        Application.Run(new SetupForm());
    }

    internal static string DefaultDir()
    {
        string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        return Path.Combine(Path.Combine(local, "Programs"), "LIGHT TABLE");
    }

    internal static bool IsAdmin()
    {
        try
        {
            WindowsIdentity id = WindowsIdentity.GetCurrent();
            WindowsPrincipal p = new WindowsPrincipal(id);
            return p.IsInRole(WindowsBuiltInRole.Administrator);
        }
        catch { return false; }
    }

    internal static bool IsAppRunning()
    {
        string[] names = new string[] { "LightTable", "LIGHT TABLE" };
        foreach (string n in names)
        {
            try
            {
                Process[] list = Process.GetProcessesByName(n);
                foreach (Process p in list)
                {
                    try { if (!p.HasExited && p.Id != Process.GetCurrentProcess().Id) return true; }
                    catch { }
                }
            }
            catch { }
        }
        return false;
    }

    internal static bool KillRunningApp()
    {
        string[] names = new string[] { "LightTable", "LIGHT TABLE" };
        foreach (string n in names)
        {
            try
            {
                foreach (Process p in Process.GetProcessesByName(n))
                {
                    try
                    {
                        if (p.Id == Process.GetCurrentProcess().Id) continue;
                        p.CloseMainWindow();
                        if (!p.WaitForExit(2500)) { p.Kill(); p.WaitForExit(2500); }
                    }
                    catch { }
                }
            }
            catch { }
        }

        // 同时关闭旧版 Electron 打包目录内残留的子进程 mpv.exe
        try
        {
            foreach (Process p in Process.GetProcessesByName("mpv"))
            {
                try
                {
                    string exePath = p.MainModule != null ? p.MainModule.FileName : "";
                    if (exePath.IndexOf("LIGHT TABLE", StringComparison.OrdinalIgnoreCase) >= 0 ||
                        exePath.IndexOf("light-table", StringComparison.OrdinalIgnoreCase) >= 0)
                    {
                        p.Kill();
                        p.WaitForExit(2000);
                    }
                }
                catch { }
            }
        }
        catch { }

        for (int i = 0; i < 20; i++)
        {
            if (!IsAppRunning()) return true;
            Thread.Sleep(150);
        }
        return !IsAppRunning();
    }

    private static void ParseArgs(string[] args)
    {
        TargetDir = DefaultDir();
        if (args == null) return;
        for (int i = 0; i < args.Length; i++)
        {
            string a = args[i];
            if (string.Equals(a, "--silent", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(a, "/S", StringComparison.OrdinalIgnoreCase))
                Silent = true;
            else if (string.Equals(a, "--no-cert", StringComparison.OrdinalIgnoreCase))
                NoCert = true;
            else if (string.Equals(a, "--no-desktop", StringComparison.OrdinalIgnoreCase))
                NoDesktop = true;
            else if (string.Equals(a, "--no-launch", StringComparison.OrdinalIgnoreCase))
                NoLaunch = true;
            else if (string.Equals(a, "--dir", StringComparison.OrdinalIgnoreCase) && i + 1 < args.Length)
            {
                TargetDir = args[++i];
                DirSpecified = true;
            }
            else if (string.Equals(a, "--log", StringComparison.OrdinalIgnoreCase) && i + 1 < args.Length)
                LogPath = args[++i];
        }
        try { TargetDir = Path.GetFullPath(TargetDir); } catch { }
    }

    internal static void SilentLog(string line)
    {
        if (string.IsNullOrEmpty(LogPath)) return;
        try { File.AppendAllText(LogPath, line + "\r\n", System.Text.Encoding.UTF8); }
        catch { }
    }
}

internal static class Installer
{
    internal static bool RequiresAdminForPath(string dir)
    {
        if (string.IsNullOrEmpty(dir)) return false;
        string full;
        try { full = Path.GetFullPath(dir).TrimEnd('\\') + "\\"; }
        catch { return false; }

        string[] sysDirs = new string[]
        {
            Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),
            Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86),
            Environment.GetFolderPath(Environment.SpecialFolder.Windows)
        };
        foreach (string s in sysDirs)
        {
            if (string.IsNullOrEmpty(s)) continue;
            string prefix = s.TrimEnd('\\') + "\\";
            if (full.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
                return true;
        }
        return false;
    }

    internal static string PreviousNativeInstallDir()
    {
        foreach (bool machine in new bool[] { false, true })
        {
            try
            {
                RegistryKey baseKey = machine ? Registry.LocalMachine : Registry.CurrentUser;
                using (RegistryKey k = baseKey.OpenSubKey(SetupProgram.RegPath))
                {
                    if (k != null)
                    {
                        string loc = k.GetValue("InstallLocation") as string;
                        if (!string.IsNullOrEmpty(loc)) return loc.Trim('"', ' ');
                    }
                }
            }
            catch { }
        }
        return null;
    }

    /// <summary>防止用户误选盘符根目录、桌面、下载目录时误删个人文件。</summary>
    internal static bool IsSafeDirectoryToClean(string dir)
    {
        if (string.IsNullOrEmpty(dir)) return false;
        string full;
        try { full = Path.GetFullPath(dir).TrimEnd('\\'); }
        catch { return false; }

        if (full.Length <= 3) return false; // 如 C:

        string[] protectedDirs = new string[]
        {
            Environment.GetFolderPath(Environment.SpecialFolder.Windows),
            Environment.GetFolderPath(Environment.SpecialFolder.System),
            Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),
            Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86),
            Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
            Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
            Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments),
            Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs")
        };

        foreach (string p in protectedDirs)
        {
            if (string.IsNullOrEmpty(p)) continue;
            string norm = p.TrimEnd('\\');
            if (string.Equals(full, norm, StringComparison.OrdinalIgnoreCase))
                return false;
        }
        return true;
    }

    private static string ExtractDirFromUninstallValue(string raw)
    {
        if (string.IsNullOrEmpty(raw)) return null;
        string s = raw.Trim();
        string exePath = null;
        if (s.StartsWith("\"", StringComparison.Ordinal))
        {
            int endQuote = s.IndexOf('"', 1);
            if (endQuote > 1) exePath = s.Substring(1, endQuote - 1);
        }
        else
        {
            int exeIdx = s.IndexOf(".exe", StringComparison.OrdinalIgnoreCase);
            if (exeIdx > 0) exePath = s.Substring(0, exeIdx + 4);
        }
        if (string.IsNullOrEmpty(exePath)) return null;
        int comma = exePath.LastIndexOf(',');
        if (comma > 0 && !exePath.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
            exePath = exePath.Substring(0, comma);
        try { return Path.GetDirectoryName(exePath); }
        catch { return null; }
    }

    /// <summary>扫描注册表与默认路径，找出所有旧版（v1.x Electron / NSIS 与旧 v2.0）的安装位置并清理陈旧注册表项。</summary>
    private static List<string> DiscoverAndCleanLegacyRegistry(Action<string> log)
    {
        List<string> dirs = new List<string>();
        string[] roots = new string[]
        {
            @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            @"SOFTWARE\Wow6432Node\Microsoft\Windows\CurrentVersion\Uninstall"
        };

        RegistryKey[] hives = new RegistryKey[] { Registry.CurrentUser, Registry.LocalMachine };

        foreach (RegistryKey hive in hives)
        {
            foreach (string rootPath in roots)
            {
                List<string> toDelete = new List<string>();
                try
                {
                    using (RegistryKey uninstallRoot = hive.OpenSubKey(rootPath, false))
                    {
                        if (uninstallRoot == null) continue;
                        foreach (string subName in uninstallRoot.GetSubKeyNames())
                        {
                            try
                            {
                                using (RegistryKey sub = uninstallRoot.OpenSubKey(subName, false))
                                {
                                    if (sub == null) continue;
                                    string displayName = (sub.GetValue("DisplayName") as string) ?? "";
                                    bool match =
                                        string.Equals(subName, "LightTable", StringComparison.OrdinalIgnoreCase) ||
                                        subName.IndexOf("studio.lighttable", StringComparison.OrdinalIgnoreCase) >= 0 ||
                                        displayName.StartsWith("LIGHT TABLE", StringComparison.OrdinalIgnoreCase);

                                    if (!match) continue;

                                    string loc = sub.GetValue("InstallLocation") as string;
                                    if (!string.IsNullOrEmpty(loc)) AddUniqueDir(dirs, loc.Trim('"', ' '));

                                    string uninst = sub.GetValue("UninstallString") as string;
                                    AddUniqueDir(dirs, ExtractDirFromUninstallValue(uninst));

                                    string icon = sub.GetValue("DisplayIcon") as string;
                                    AddUniqueDir(dirs, ExtractDirFromUninstallValue(icon));

                                    if (!string.Equals(subName, "LightTable", StringComparison.OrdinalIgnoreCase))
                                        toDelete.Add(subName);
                                }
                            }
                            catch { }
                        }
                    }

                    foreach (string oldKey in toDelete)
                    {
                        try
                        {
                            using (RegistryKey writableRoot = hive.OpenSubKey(rootPath, true))
                            {
                                if (writableRoot != null)
                                {
                                    writableRoot.DeleteSubKeyTree(oldKey, false);
                                    if (log != null) log("已移除旧版卸载注册表项：" + oldKey);
                                }
                            }
                        }
                        catch { }
                    }
                }
                catch { }
            }
        }

        // 常见历史默认目录（Electron NSIS / 旧版目录）
        string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        string pf = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
        AddUniqueDir(dirs, Path.Combine(Path.Combine(local, "Programs"), "LIGHT TABLE"));
        AddUniqueDir(dirs, Path.Combine(Path.Combine(local, "Programs"), "light-table"));
        AddUniqueDir(dirs, Path.Combine(local, "LIGHT TABLE"));
        AddUniqueDir(dirs, Path.Combine(local, "LightTable"));
        if (!string.IsNullOrEmpty(pf))
        {
            AddUniqueDir(dirs, Path.Combine(pf, "LIGHT TABLE"));
            AddUniqueDir(dirs, Path.Combine(pf, "LightTable"));
        }

        return dirs;
    }

    private static void AddUniqueDir(List<string> list, string rawDir)
    {
        if (string.IsNullOrEmpty(rawDir)) return;
        string full;
        try { full = Path.GetFullPath(rawDir).TrimEnd('\\'); }
        catch { return; }
        if (!IsSafeDirectoryToClean(full)) return;
        foreach (string existing in list)
        {
            if (string.Equals(existing, full, StringComparison.OrdinalIgnoreCase))
                return;
        }
        list.Add(full);
    }

    internal static void CleanDirectoryContents(string dir, Action<string> log)
    {
        if (string.IsNullOrEmpty(dir) || !Directory.Exists(dir)) return;
        if (!IsSafeDirectoryToClean(dir)) return;

        int removedFiles = 0;
        int removedDirs = 0;

        foreach (string entry in Directory.GetFileSystemEntries(dir))
        {
            // 如果用户把安装包本身放在目标目录里运行，跳过安装包自身进程文件
            if (string.Equals(Path.GetFullPath(entry), Path.GetFullPath(Application.ExecutablePath), StringComparison.OrdinalIgnoreCase))
                continue;

            try
            {
                if (Directory.Exists(entry))
                {
                    ClearReadOnlyRecursive(entry);
                    Directory.Delete(entry, true);
                    removedDirs++;
                }
                else
                {
                    File.SetAttributes(entry, FileAttributes.Normal);
                    File.Delete(entry);
                    removedFiles++;
                }
            }
            catch (Exception ex)
            {
                if (log != null) log("跳过占用项：" + Path.GetFileName(entry) + " (" + ex.Message + ")");
            }
        }

        if (log != null && (removedFiles > 0 || removedDirs > 0))
            log(string.Format("已清理目录 {0}（{1} 个文件，{2} 个子文件夹）", dir, removedFiles, removedDirs));
    }

    private static void ClearReadOnlyRecursive(string dir)
    {
        try
        {
            foreach (string f in Directory.GetFiles(dir, "*", SearchOption.AllDirectories))
            {
                try { File.SetAttributes(f, FileAttributes.Normal); } catch { }
            }
        }
        catch { }
    }

    /// <summary>安装前彻底清理：历史安装目录 + 目标目录旧文件 + 旧 Electron 缓存 + 旧快捷方式。</summary>
    internal static void CleanAllLegacyAndOldFiles(string targetDir, Action<string> log)
    {
        if (log != null) log("正在扫描旧版本与残留文件…");

        string normTarget = Path.GetFullPath(targetDir).TrimEnd('\\');
        List<string> oldDirs = DiscoverAndCleanLegacyRegistry(log);

        foreach (string oldDir in oldDirs)
        {
            if (!Directory.Exists(oldDir)) continue;
            bool sameAsTarget = string.Equals(oldDir, normTarget, StringComparison.OrdinalIgnoreCase);
            if (!sameAsTarget)
            {
                if (log != null) log("发现旧版安装目录，正在清理：" + oldDir);
                CleanDirectoryContents(oldDir, log);
                try { Directory.Delete(oldDir, true); } catch { }
            }
        }

        // 清理 Electron 1.x 遗留在 AppData 里的缓存与自动更新目录
        string appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
        string localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        string[] legacyCaches = new string[]
        {
            Path.Combine(appData, "light-table"),
            Path.Combine(localAppData, "light-table-updater")
        };
        foreach (string cacheDir in legacyCaches)
        {
            if (Directory.Exists(cacheDir))
            {
                try
                {
                    ClearReadOnlyRecursive(cacheDir);
                    Directory.Delete(cacheDir, true);
                    if (log != null) log("已清理旧版缓存目录：" + cacheDir);
                }
                catch { }
            }
        }

        // 清理旧桌面与开始菜单快捷方式
        RemoveLegacyShortcuts();

        // 清理当前目标安装目录内的旧文件
        if (Directory.Exists(normTarget))
        {
            if (log != null) log("正在清理目标目录中的旧文件：" + normTarget);
            CleanDirectoryContents(normTarget, log);
        }
        Directory.CreateDirectory(normTarget);
    }

    private static void RemoveLegacyShortcuts()
    {
        string[] desktops = new string[]
        {
            Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
            SafeSpecialFolder(Environment.SpecialFolder.CommonDesktopDirectory)
        };
        foreach (string d in desktops)
        {
            if (string.IsNullOrEmpty(d)) continue;
            TryDeleteFile(Path.Combine(d, "LIGHT TABLE.lnk"));
            TryDeleteFile(Path.Combine(d, "LIGHT TABLE 检片台.lnk"));
        }

        string[] menus = new string[]
        {
            Environment.GetFolderPath(Environment.SpecialFolder.Programs),
            SafeSpecialFolder(Environment.SpecialFolder.CommonPrograms)
        };
        foreach (string m in menus)
        {
            if (string.IsNullOrEmpty(m)) continue;
            TryDeleteFile(Path.Combine(m, "LIGHT TABLE.lnk"));
            string folder = Path.Combine(m, "LIGHT TABLE");
            if (Directory.Exists(folder))
            {
                try { Directory.Delete(folder, true); } catch { }
            }
        }
    }

    private static string SafeSpecialFolder(Environment.SpecialFolder sf)
    {
        try { return Environment.GetFolderPath(sf); }
        catch { return null; }
    }

    private static void TryDeleteFile(string p)
    {
        try { if (File.Exists(p)) File.Delete(p); } catch { }
    }

    internal static void ExtractAll(string dir, Action<string> log, Action<int, string> progress)
    {
        Directory.CreateDirectory(dir);
        Assembly asm = Assembly.GetExecutingAssembly();

        using (Stream s = asm.GetManifestResourceStream("payload.zip"))
        {
            if (s == null) throw new Exception("安装包损坏：找不到内嵌程序载荷。");
            using (ZipArchive zip = new ZipArchive(s, ZipArchiveMode.Read))
            {
                int total = Math.Max(1, zip.Entries.Count + 1);
                int done = 0;
                foreach (ZipArchiveEntry e in zip.Entries)
                {
                    if (string.IsNullOrEmpty(e.Name)) continue;
                    string rel = e.FullName.Replace('\\', '/');
                    string target = Path.Combine(dir, rel.Replace('/', '\\'));
                    Directory.CreateDirectory(Path.GetDirectoryName(target));
                    int pct = Math.Min(88, 15 + (done * 73) / total);
                    if (progress != null) progress(pct, "正在释放 " + rel);
                    else if (log != null) log("正在释放 " + rel);

                    using (Stream input = e.Open())
                    using (FileStream output = File.Create(target))
                        input.CopyTo(output);
                    done++;
                }
            }
        }

        if (progress != null) progress(92, "正在释放卸载程序 Uninstall.exe");
        else if (log != null) log("正在释放卸载程序 Uninstall.exe");

        using (Stream us = asm.GetManifestResourceStream("uninstall.exe"))
        {
            if (us != null)
            {
                string un = Path.Combine(dir, "Uninstall.exe");
                using (FileStream output = File.Create(un))
                    us.CopyTo(output);
            }
        }

        if (progress != null) progress(96, "正在写入系统应用与卸载登记…");
        RefreshShellIconCache();
    }

    [System.Runtime.InteropServices.DllImport("shell32.dll", CharSet = System.Runtime.InteropServices.CharSet.Auto, SetLastError = true)]
    private static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);

    internal static void RefreshShellIconCache()
    {
        try
        {
            SHChangeNotify(0x08000000, 0x0000, IntPtr.Zero, IntPtr.Zero);
            ProcessStartInfo psi = new ProcessStartInfo("ie4uinit.exe", "-show");
            psi.CreateNoWindow = true;
            psi.UseShellExecute = false;
            Process p = Process.Start(psi);
            if (p != null) p.WaitForExit(2000);
        }
        catch { }
    }

    internal static void WriteRegistry(string dir, bool machine)
    {
        // 先清理另一侧 hive 避免系统应用列表重复显示
        try
        {
            RegistryKey other = machine ? Registry.CurrentUser : Registry.LocalMachine;
            other.DeleteSubKeyTree(SetupProgram.RegPath, false);
        }
        catch { }

        RegistryKey baseKey = machine ? Registry.LocalMachine : Registry.CurrentUser;
        try
        {
            using (RegistryKey k = baseKey.CreateSubKey(SetupProgram.RegPath))
            {
                if (k == null) return;
                k.SetValue("DisplayName", SetupProgram.AppName);
                k.SetValue("DisplayVersion", SetupProgram.AppVersion);
                k.SetValue("Publisher", SetupProgram.Publisher);
                k.SetValue("InstallLocation", dir);
                k.SetValue("DisplayIcon", Path.Combine(dir, "LightTable.exe"));
                k.SetValue("UninstallString", "\"" + Path.Combine(dir, "Uninstall.exe") + "\"");
                k.SetValue("QuietUninstallString", "\"" + Path.Combine(dir, "Uninstall.exe") + "\" --silent");
                k.SetValue("NoModify", 1, RegistryValueKind.DWord);
                k.SetValue("NoRepair", 1, RegistryValueKind.DWord);
                k.SetValue("EstimatedSize", 132000, RegistryValueKind.DWord);
            }
        }
        catch
        {
            // 若 HKLM 写入受限，自动回退写入 HKCU
            if (machine) WriteRegistry(dir, false);
        }
    }

    internal static void CreateDesktopShortcut(string dir)
    {
        string desktop = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
        CreateShortcut(Path.Combine(desktop, SetupProgram.AppName + ".lnk"), dir, "LightTable.exe");
    }

    internal static void CreateStartMenuShortcut(string dir)
    {
        try
        {
            string menu = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), SetupProgram.AppName);
            Directory.CreateDirectory(menu);
            CreateShortcut(Path.Combine(menu, SetupProgram.AppName + ".lnk"), dir, "LightTable.exe");
            CreateShortcut(Path.Combine(menu, "卸载 " + SetupProgram.AppName + ".lnk"), dir, "Uninstall.exe");
        }
        catch { }
    }

    private static void CreateShortcut(string linkPath, string dir, string exeName)
    {
        try
        {
            Type t = Type.GetTypeFromProgID("WScript.Shell");
            dynamic shell = Activator.CreateInstance(t);
            dynamic sc = shell.CreateShortcut(linkPath);
            sc.TargetPath = Path.Combine(dir, exeName);
            sc.WorkingDirectory = dir;
            sc.IconLocation = Path.Combine(dir, exeName) + ",0";
            sc.Description = SetupProgram.AppTitle;
            sc.Save();
        }
        catch { }
    }

    internal static void ImportCaspianCertificate(bool machine, Action<string> log)
    {
        try
        {
            Assembly asm = Assembly.GetExecutingAssembly();
            byte[] certBytes;
            using (Stream cs = asm.GetManifestResourceStream("caspian.cer"))
            {
                if (cs == null) return;
                using (MemoryStream ms = new MemoryStream())
                {
                    cs.CopyTo(ms);
                    certBytes = ms.ToArray();
                }
            }

            X509Certificate2 cert = new X509Certificate2(certBytes);
            string thumb = cert.Thumbprint;

            if (IsCertInStore(StoreName.Root, StoreLocation.LocalMachine, thumb) ||
                (IsCertInStore(StoreName.Root, StoreLocation.CurrentUser, thumb) &&
                 IsCertInStore(StoreName.TrustedPublisher, StoreLocation.CurrentUser, thumb)))
            {
                if (log != null) log("发布者 Caspian 证书已在受信任存储中，无需重复导入。");
                return;
            }

            StoreLocation loc = machine ? StoreLocation.LocalMachine : StoreLocation.CurrentUser;
            if (log != null) log("正在导入发布者 Caspian 信任证书（如弹出安全提示请点「是」）…");

            AddCertToStore(StoreName.Root, loc, cert);
            AddCertToStore(StoreName.TrustedPublisher, loc, cert);

            if (log != null) log("已成功导入发布者 Caspian 证书，后续更新将识别为「已验证发布者: Caspian」。");
        }
        catch (Exception ex)
        {
            if (log != null) log("已跳过证书导入（不影响正常安装）：" + ex.Message);
        }
    }

    private static bool IsCertInStore(StoreName name, StoreLocation loc, string thumbprint)
    {
        try
        {
            using (X509Store store = new X509Store(name, loc))
            {
                store.Open(OpenFlags.ReadOnly);
                return store.Certificates.Find(X509FindType.FindByThumbprint, thumbprint, false).Count > 0;
            }
        }
        catch { return false; }
    }

    private static void AddCertToStore(StoreName name, StoreLocation loc, X509Certificate2 cert)
    {
        using (X509Store store = new X509Store(name, loc))
        {
            store.Open(OpenFlags.ReadWrite);
            if (store.Certificates.Find(X509FindType.FindByThumbprint, cert.Thumbprint, false).Count == 0)
            {
                store.Add(cert);
            }
        }
    }

    internal static void Launch(string dir)
    {
        try
        {
            ProcessStartInfo psi = new ProcessStartInfo(Path.Combine(dir, "LightTable.exe"));
            psi.WorkingDirectory = dir;
            psi.UseShellExecute = true;
            Process.Start(psi);
        }
        catch { }
    }
}

internal class SetupForm : Form
{
    private static readonly Color BgInk = Color.FromArgb(14, 14, 12);
    private static readonly Color BgPanel = Color.FromArgb(24, 24, 21);
    private static readonly Color FgPaper = Color.FromArgb(241, 234, 223);
    private static readonly Color FgMuted = Color.FromArgb(158, 151, 140);
    private static readonly Color Accent = Color.FromArgb(228, 85, 45);

    private TextBox _dir;
    private CheckBox _cleanOld;
    private CheckBox _trustCert;
    private CheckBox _desktop;
    private CheckBox _launch;
    private ProgressBar _bar;
    private TextBox _log;
    private Button _install;
    private Button _cancel;
    private volatile bool _running;
    private string _lastLog = "";

    public SetupForm()
    {
        Text = SetupProgram.AppTitle + " v" + SetupProgram.AppVersion + " 安装程序";
        ClientSize = new Size(640, 516);
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        Font = new Font("Microsoft YaHei UI", 9.2F);
        BackColor = BgInk;
        ForeColor = FgPaper;
        try { Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath); } catch { }

        Panel accentBar = new Panel();
        accentBar.BackColor = Accent;
        accentBar.SetBounds(26, 22, 4, 26);
        Controls.Add(accentBar);

        Label title = new Label();
        title.Text = "LIGHT TABLE  v" + SetupProgram.AppVersion;
        title.Font = new Font("Microsoft YaHei UI", 15.5F, FontStyle.Bold);
        title.ForeColor = FgPaper;
        title.SetBounds(38, 18, 420, 32);
        Controls.Add(title);

        Label sub = new Label();
        sub.Text = "原生 GPU 检片台 · 发布者：Caspian · 单画布 OpenGL + libmpv";
        sub.ForeColor = FgMuted;
        sub.SetBounds(38, 52, 560, 20);
        Controls.Add(sub);

        Label dl = new Label();
        dl.Text = "安装位置：";
        dl.ForeColor = FgPaper;
        dl.SetBounds(26, 92, 74, 22);
        Controls.Add(dl);

        _dir = new TextBox();
        _dir.Text = SetupProgram.TargetDir;
        _dir.BackColor = BgPanel;
        _dir.ForeColor = FgPaper;
        _dir.BorderStyle = BorderStyle.FixedSingle;
        _dir.SetBounds(102, 90, 428, 24);
        Controls.Add(_dir);

        Button browse = new Button();
        browse.Text = "浏览…";
        browse.FlatStyle = FlatStyle.Flat;
        browse.BackColor = BgPanel;
        browse.ForeColor = FgPaper;
        browse.FlatAppearance.BorderColor = Color.FromArgb(72, 69, 63);
        browse.SetBounds(538, 88, 76, 27);
        browse.Click += BrowseDir;
        Controls.Add(browse);

        _cleanOld = new CheckBox();
        _cleanOld.Text = "安装前自动清理旧版 LIGHT TABLE 文件、残留缓存与失效注册表";
        _cleanOld.Checked = true;
        _cleanOld.ForeColor = FgPaper;
        _cleanOld.SetBounds(102, 126, 510, 22);
        Controls.Add(_cleanOld);

        _trustCert = new CheckBox();
        _trustCert.Text = "导入发布者 Caspian 信任证书（首次需点一次确认，后续更新不再提示未知发布者）";
        _trustCert.Checked = !SetupProgram.NoCert;
        _trustCert.ForeColor = FgPaper;
        _trustCert.SetBounds(102, 152, 520, 22);
        Controls.Add(_trustCert);

        _desktop = new CheckBox();
        _desktop.Text = "在桌面创建快捷方式";
        _desktop.Checked = !SetupProgram.NoDesktop;
        _desktop.ForeColor = FgPaper;
        _desktop.SetBounds(102, 178, 220, 22);
        Controls.Add(_desktop);

        _launch = new CheckBox();
        _launch.Text = "安装完成后立即启动 LIGHT TABLE";
        _launch.Checked = !SetupProgram.NoLaunch;
        _launch.ForeColor = FgPaper;
        _launch.SetBounds(330, 178, 260, 22);
        Controls.Add(_launch);

        _bar = new ProgressBar();
        _bar.SetBounds(26, 214, 588, 16);
        Controls.Add(_bar);

        _log = new TextBox();
        _log.Multiline = true;
        _log.ScrollBars = ScrollBars.Vertical;
        _log.ReadOnly = true;
        _log.BackColor = BgPanel;
        _log.ForeColor = FgMuted;
        _log.BorderStyle = BorderStyle.FixedSingle;
        _log.SetBounds(26, 240, 588, 200);
        _log.Text = "准备就绪。点击「开始安装」将自动关闭旧进程、清理旧版本残留、导入 Caspian 信任证书并安装 v" + SetupProgram.AppVersion + "。\r\n";
        Controls.Add(_log);

        _install = new Button();
        _install.Text = "开始安装";
        _install.FlatStyle = FlatStyle.Flat;
        _install.BackColor = Accent;
        _install.ForeColor = Color.White;
        _install.FlatAppearance.BorderSize = 0;
        _install.Font = new Font("Microsoft YaHei UI", 9.5F, FontStyle.Bold);
        _install.SetBounds(410, 456, 122, 36);
        _install.Click += StartInstall;
        Controls.Add(_install);

        _cancel = new Button();
        _cancel.Text = "取消";
        _cancel.FlatStyle = FlatStyle.Flat;
        _cancel.BackColor = BgPanel;
        _cancel.ForeColor = FgPaper;
        _cancel.FlatAppearance.BorderColor = Color.FromArgb(72, 69, 63);
        _cancel.SetBounds(540, 456, 74, 36);
        _cancel.Click += delegate { if (!_running) Close(); };
        Controls.Add(_cancel);
    }

    private void BrowseDir(object sender, EventArgs e)
    {
        using (FolderBrowserDialog d = new FolderBrowserDialog())
        {
            d.Description = "选择安装目录";
            if (Directory.Exists(_dir.Text)) d.SelectedPath = _dir.Text;
            if (d.ShowDialog(this) == DialogResult.OK)
            {
                string picked = d.SelectedPath.TrimEnd('\\');
                string leaf = Path.GetFileName(picked);
                if (leaf == null ||
                    (!string.Equals(leaf, "LIGHT TABLE", StringComparison.OrdinalIgnoreCase) &&
                     !string.Equals(leaf, "LightTable", StringComparison.OrdinalIgnoreCase)))
                {
                    picked = Path.Combine(picked, "LIGHT TABLE");
                }
                _dir.Text = picked;
            }
        }
    }

    private void AppendLog(string line)
    {
        if (line == _lastLog) return;
        _lastLog = line;
        _log.AppendText(line + "\r\n");
    }

    private void StartInstall(object sender, EventArgs e)
    {
        if (_running) return;
        string dir = _dir.Text.Trim();
        if (dir.Length == 0) { MessageBox.Show(this, "请填写安装位置。", Text); return; }
        try { dir = Path.GetFullPath(dir); }
        catch { MessageBox.Show(this, "安装路径不合法。", Text); return; }

        if (!Installer.IsSafeDirectoryToClean(dir))
        {
            dir = Path.Combine(dir, "LIGHT TABLE");
            _dir.Text = dir;
        }

        if (SetupProgram.IsAppRunning())
        {
            AppendLog("检测到正在运行的 LIGHT TABLE，正在自动关闭…");
            if (!SetupProgram.KillRunningApp())
            {
                MessageBox.Show(this, "无法自动关闭正在运行的 LIGHT TABLE，请先手动关闭软件窗口后再试。", Text,
                    MessageBoxButtons.OK, MessageBoxIcon.Warning);
                return;
            }
            AppendLog("已关闭正在运行的 LIGHT TABLE。");
        }

        bool cleanOld = _cleanOld.Checked;
        bool trustCert = _trustCert.Checked;
        bool makeDesktop = _desktop.Checked;
        bool launchAfter = _launch.Checked;

        _running = true;
        _install.Enabled = false;
        _cancel.Enabled = false;
        _bar.Value = 5;

        string error = null;
        Thread t = new Thread(delegate ()
        {
            try
            {
                AppendLogSafe("安装目标目录：" + dir);
                if (cleanOld)
                {
                    SetBar(10);
                    Installer.CleanAllLegacyAndOldFiles(dir, AppendLogSafe);
                }
                else
                {
                    Directory.CreateDirectory(dir);
                }

                Installer.ExtractAll(dir, AppendLogSafe, delegate (int pct, string msg)
                {
                    AppendLogSafe(msg);
                    SetBar(pct);
                });

                if (trustCert)
                {
                    SetBar(95);
                    Installer.ImportCaspianCertificate(SetupProgram.IsAdmin(), AppendLogSafe);
                }

                Installer.WriteRegistry(dir, SetupProgram.IsAdmin());
                AppendLogSafe("正在创建快捷方式…");
                if (makeDesktop) Installer.CreateDesktopShortcut(dir);
                Installer.CreateStartMenuShortcut(dir);
                SetBar(100);
                AppendLogSafe("全部安装完成！");
            }
            catch (Exception ex)
            {
                error = ex.Message;
            }
            BeginInvoke((MethodInvoker)delegate { Finish(dir, error, makeDesktop, launchAfter); });
        });
        t.IsBackground = true;
        t.Start();
    }

    private void AppendLogSafe(string line)
    {
        if (InvokeRequired) { BeginInvoke((MethodInvoker)delegate { AppendLog(line); }); return; }
        AppendLog(line);
    }

    private void SetBar(int pct)
    {
        if (InvokeRequired) { BeginInvoke((MethodInvoker)delegate { SetBar(pct); }); return; }
        if (pct < 0) pct = 0;
        if (pct > 100) pct = 100;
        _bar.Value = pct;
    }

    private void Finish(string dir, string error, bool makeDesktop, bool launchAfter)
    {
        _running = false;
        _install.Enabled = true;
        _cancel.Enabled = true;

        if (error != null)
        {
            AppendLog("安装失败：" + error);
            string hint = (error.IndexOf("拒绝访问", StringComparison.Ordinal) >= 0 ||
                           error.IndexOf("Access", StringComparison.OrdinalIgnoreCase) >= 0 ||
                           error.IndexOf("denied", StringComparison.OrdinalIgnoreCase) >= 0)
                ? "\r\n\r\n可点击「浏览…」换到非系统盘目录，或右键安装包选择“以管理员身份运行”。"
                : "";
            MessageBox.Show(this, "安装未完成：\r\n" + error + hint, Text, MessageBoxButtons.OK, MessageBoxIcon.Error);
            return;
        }

        MessageBox.Show(this,
            "「LIGHT TABLE v" + SetupProgram.AppVersion + "」安装完成！\r\n\r\n安装位置：" + dir +
            (makeDesktop ? "\r\n已生成桌面与开始菜单快捷方式。" : "\r\n已生成开始菜单快捷方式。"),
            Text, MessageBoxButtons.OK, MessageBoxIcon.Information);

        if (launchAfter)
            Installer.Launch(dir);

        Close();
    }
}

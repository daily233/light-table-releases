using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

static class UninstallProgram
{
    private const string AppName = "LIGHT TABLE";

    [DllImport("user32.dll")]
    private static extern bool SetProcessDPIAware();

    [STAThread]
    static void Main(string[] args)
    {
        try { SetProcessDPIAware(); } catch { }

        bool silent = false;
        if (args != null)
        {
            foreach (string a in args)
            {
                if (string.Equals(a, "--silent", StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(a, "/S", StringComparison.OrdinalIgnoreCase))
                    silent = true;
            }
        }

        string selfExe = Path.GetFullPath(Application.ExecutablePath);
        string dir = Path.GetFullPath(AppDomain.CurrentDomain.BaseDirectory).TrimEnd('\\');

        if (IsAppRunning())
        {
            if (silent)
            {
                if (!KillApp())
                {
                    Console.Error.WriteLine("LIGHT TABLE 正在运行，无法关闭。");
                    Environment.Exit(1);
                }
            }
            else
            {
                if (MessageBox.Show("「" + AppName + "」正在运行，卸载前需要先关闭它。\n\n现在自动关闭并继续卸载吗？",
                        "卸载 " + AppName, MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes)
                    return;
                if (!KillApp())
                {
                    MessageBox.Show("无法关闭正在运行的程序，请手动关闭后再卸载。", "卸载 " + AppName,
                        MessageBoxButtons.OK, MessageBoxIcon.Warning);
                    return;
                }
            }
        }

        if (!silent && MessageBox.Show("确定要卸载「" + AppName + "」吗？\n\n将彻底删除安装目录中的程序文件：\n" + dir,
                "卸载 " + AppName, MessageBoxButtons.YesNo, MessageBoxIcon.Question,
                MessageBoxDefaultButton.Button2) != DialogResult.Yes)
            return;

        // 1. 清理桌面/开始菜单快捷方式与卸载注册表
        try
        {
            RemoveShortcuts(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
                Environment.GetFolderPath(Environment.SpecialFolder.Programs));
            try
            {
                RemoveShortcuts(Environment.GetFolderPath(Environment.SpecialFolder.CommonDesktopDirectory),
                    Environment.GetFolderPath(Environment.SpecialFolder.CommonPrograms));
            }
            catch { }

            DeleteReg(Registry.LocalMachine, @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\LightTable");
            DeleteReg(Registry.CurrentUser, @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\LightTable");
            DeleteReg(Registry.LocalMachine, @"SOFTWARE\Wow6432Node\Microsoft\Windows\CurrentVersion\Uninstall\LightTable");
        }
        catch (Exception ex)
        {
            if (!silent)
                MessageBox.Show("清理快捷方式或注册表时出错：" + ex.Message, AppName);
        }

        // 2. 立即同步删除目录内所有程序文件（除 Uninstall.exe 自身外）
        string lockedError = null;
        bool safeDir = IsSafeDirectoryToRemove(dir);
        if (safeDir)
        {
            Thread.Sleep(200);
            lockedError = DeleteAppFilesExceptSelf(dir, selfExe);
        }

        // 3. 先告知用户卸载结果（避免弹窗阻塞导致后台删除超时失败）
        if (!silent)
        {
            if (lockedError != null)
            {
                MessageBox.Show(
                    "部分文件当前被占用或权限不足，未能立即删除：\n" + lockedError +
                    "\n\n卸载程序退出后会自动重试清理目录。",
                    AppName, MessageBoxButtons.OK, MessageBoxIcon.Warning);
            }
            else
            {
                MessageBox.Show("已彻底卸载「" + AppName + "」。", AppName,
                    MessageBoxButtons.OK, MessageBoxIcon.Information);
            }
        }

        // 4. 释放自身进程目录锁，并从 %TEMP% 启动后台重试脚本删除 Uninstall.exe 与整个安装目录
        if (safeDir)
        {
            try { Environment.CurrentDirectory = Path.GetTempPath(); } catch { }
            try
            {
                string cmd = "/c for /L %i in (1,1,12) do (if exist \"" + dir +
                             "\" (ping 127.0.0.1 -n 2 >nul & rmdir /s /q \"" + dir + "\" 2>nul))";
                ProcessStartInfo psi = new ProcessStartInfo("cmd.exe", cmd);
                psi.WorkingDirectory = Path.GetTempPath();
                psi.UseShellExecute = false;
                psi.CreateNoWindow = true;
                psi.WindowStyle = ProcessWindowStyle.Hidden;
                Process.Start(psi);
            }
            catch { }
        }
    }

    private static string DeleteAppFilesExceptSelf(string dir, string selfExe)
    {
        if (!Directory.Exists(dir)) return null;
        string firstError = null;

        for (int attempt = 0; attempt < 3; attempt++)
        {
            firstError = null;
            foreach (string entry in Directory.GetFileSystemEntries(dir))
            {
                string full = Path.GetFullPath(entry);
                if (string.Equals(full, selfExe, StringComparison.OrdinalIgnoreCase))
                    continue;

                try
                {
                    if (Directory.Exists(full))
                    {
                        ClearReadOnlyRecursive(full);
                        Directory.Delete(full, true);
                    }
                    else
                    {
                        File.SetAttributes(full, FileAttributes.Normal);
                        File.Delete(full);
                    }
                }
                catch (Exception ex)
                {
                    if (firstError == null)
                        firstError = Path.GetFileName(full) + " (" + ex.Message + ")";
                }
            }

            if (firstError == null) break;
            Thread.Sleep(300);
        }

        return firstError;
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

    private static bool IsSafeDirectoryToRemove(string dir)
    {
        if (string.IsNullOrEmpty(dir) || dir.Length <= 3) return false;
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
            if (string.Equals(dir, p.TrimEnd('\\'), StringComparison.OrdinalIgnoreCase))
                return false;
        }
        return true;
    }

    private static void RemoveShortcuts(string desktopDir, string programsDir)
    {
        if (!string.IsNullOrEmpty(desktopDir))
        {
            TryDeleteFile(Path.Combine(desktopDir, "LIGHT TABLE.lnk"));
            TryDeleteFile(Path.Combine(desktopDir, "LIGHT TABLE 检片台.lnk"));
        }
        if (!string.IsNullOrEmpty(programsDir))
        {
            TryDeleteFile(Path.Combine(programsDir, "LIGHT TABLE.lnk"));
            string startDir = Path.Combine(programsDir, "LIGHT TABLE");
            if (Directory.Exists(startDir))
            {
                try { Directory.Delete(startDir, true); } catch { }
            }
        }
    }

    private static void TryDeleteFile(string path)
    {
        try { if (File.Exists(path)) File.Delete(path); } catch { }
    }

    private static bool IsAppRunning()
    {
        string[] names = new string[] { "LightTable", "LIGHT TABLE" };
        foreach (string n in names)
        {
            try
            {
                foreach (Process p in Process.GetProcessesByName(n))
                {
                    if (!p.HasExited && p.Id != Process.GetCurrentProcess().Id) return true;
                }
            }
            catch { }
        }
        return false;
    }

    private static bool KillApp()
    {
        string[] names = new string[] { "LightTable", "LIGHT TABLE" };
        foreach (string n in names)
        {
            try
            {
                foreach (Process p in Process.GetProcessesByName(n))
                {
                    if (p.Id == Process.GetCurrentProcess().Id) continue;
                    try { p.CloseMainWindow(); p.WaitForExit(2000); } catch { }
                    try { if (!p.HasExited) { p.Kill(); p.WaitForExit(2000); } } catch { }
                }
            }
            catch { }
        }
        for (int i = 0; i < 15; i++)
        {
            if (!IsAppRunning()) return true;
            Thread.Sleep(150);
        }
        return !IsAppRunning();
    }

    private static void DeleteReg(RegistryKey root, string path)
    {
        try { root.DeleteSubKeyTree(path, false); }
        catch { }
    }
}

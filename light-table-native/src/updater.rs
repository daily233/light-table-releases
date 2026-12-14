use std::sync::mpsc;

pub enum UpdateMsg {
    Status(String),
    Available(String),
    Done(String),
    Error(String),
}

pub fn spawn_silent_update_check(tx: mpsc::Sender<UpdateMsg>, ctx: egui::Context) {
    spawn_github_update_inner(tx, ctx, true);
}

pub fn spawn_github_update(tx: mpsc::Sender<UpdateMsg>, ctx: egui::Context) {
    spawn_github_update_inner(tx, ctx, false);
}

fn spawn_github_update_inner(tx: mpsc::Sender<UpdateMsg>, ctx: egui::Context, check_only: bool) {
    let current_ver = env!("CARGO_PKG_VERSION").to_string();
    std::thread::spawn(move || {
        let send = |msg: UpdateMsg| {
            let _ = tx.send(msg);
            ctx.request_repaint();
        };

        if !check_only {
            send(UpdateMsg::Status(format!(
                "正在检查 GitHub 更新（当前 v{current_ver}）…"
            )));
        }

        #[cfg(not(target_os = "windows"))]
        {
            if !check_only {
                send(UpdateMsg::Error("自动更新仅支持 Windows 版本".into()));
            }
            return;
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;

            let script = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'Stop'
$currentVer = $env:LT_CURRENT_VER
$repo = 'daily233/light-table-releases'

function Get-GhToken {
  if ($env:GH_TOKEN) { return $env:GH_TOKEN.Trim() }
  if ($env:GITHUB_TOKEN) { return $env:GITHUB_TOKEN.Trim() }
  try {
    $t = (& gh auth token 2>$null)
    if ($LASTEXITCODE -eq 0 -and $t) { return ($t | Select-Object -First 1).Trim() }
  } catch {}
  try {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = 'git'
    $psi.Arguments = 'credential fill'
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $p = [System.Diagnostics.Process]::Start($psi)
    $p.StandardInput.WriteLine('protocol=https')
    $p.StandardInput.WriteLine('host=github.com')
    $p.StandardInput.WriteLine('')
    $p.StandardInput.Close()
    $out = $p.StandardOutput.ReadToEnd()
    $p.WaitForExit(4000) | Out-Null
    foreach ($line in ($out -split "`r?`n")) {
      if ($line -match '^password=(.+)$') { return $Matches[1].Trim() }
    }
  } catch {}
  return ''
}

$token = Get-GhToken
$headers = @{ 'User-Agent' = 'LightTable-Updater'; 'Accept' = 'application/vnd.github+json' }
if ($token) { $headers['Authorization'] = "Bearer $token" }

try {
  $releases = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases?per_page=15" -Headers $headers -TimeoutSec 20
} catch {
  if (-not $token) {
    Write-Output "ERR:未检测到 GitHub 登录凭据，请先登录 GitHub Desktop 或 gh CLI"
  } else {
    Write-Output ("ERR:检查更新失败：" + $_.Exception.Message)
  }
  exit 1
}

$latest = $null
$latestVer = $null
foreach ($r in $releases) {
  if ($r.tag_name -match '^light-table-native-v(\d+\.\d+\.\d+)$') {
    $v = [version]$Matches[1]
    if (-not $latestVer -or $v -gt $latestVer) {
      $latestVer = $v
      $latest = $r
    }
  }
}

if (-not $latest) {
  Write-Output "ERR:未找到可用的 LIGHT TABLE 发布版本"
  exit 1
}

$curV = [version]$currentVer
if ($latestVer -le $curV) {
  Write-Output "UPTODATE:$currentVer"
  exit 0
}

$asset = $latest.assets | Where-Object { $_.name -match '^LightTable_v.*_Setup\.exe$' } | Select-Object -First 1
if (-not $asset) {
  Write-Output "ERR:新版本 v$latestVer 尚未生成安装包"
  exit 1
}

if ($env:LT_CHECK_ONLY -eq '1') {
  Write-Output "AVAILABLE:$latestVer"
  exit 0
}

$dest = Join-Path $env:TEMP $asset.name
Write-Output "STAGE:发现新版本 v$latestVer，开始下载…"
[Console]::Out.Flush()

$req = [System.Net.HttpWebRequest]::Create($asset.browser_download_url)
$req.UserAgent = 'LightTable-Updater'
$req.Timeout = 30000
$req.ReadWriteTimeout = 60000
$resp = $req.GetResponse()
$total = $resp.ContentLength
$inStream = $resp.GetResponseStream()
$outStream = [System.IO.File]::Create($dest)
try {
  $buf = New-Object byte[] 65536
  $done = 0L
  $lastPct = -1
  while (($read = $inStream.Read($buf, 0, $buf.Length)) -gt 0) {
    $outStream.Write($buf, 0, $read)
    $done += $read
    if ($total -gt 0) {
      $pct = [int][math]::Floor(($done * 100.0) / $total)
      if ($pct -ge $lastPct + 2 -or $pct -eq 100) {
        $lastPct = $pct
        $doneMb = [math]::Round($done / 1MB, 1)
        $totMb = [math]::Round($total / 1MB, 1)
        Write-Output "PROGRESS:$latestVer|$pct|$doneMb|$totMb"
        [Console]::Out.Flush()
      }
    }
  }
} finally {
  $outStream.Close()
  $inStream.Close()
  $resp.Close()
}

# Ensure no Zone.Identifier / MOTW exists on the downloaded installer
Unblock-File -Path $dest -ErrorAction SilentlyContinue

Write-Output "STAGE:下载完成，正在静默安装 v$latestVer 并重启…"
[Console]::Out.Flush()
Start-Process -FilePath $dest -ArgumentList '--silent','--no-cert'
Write-Output "LAUNCHED:$latestVer"
[Console]::Out.Flush()
"#;

            let child = std::process::Command::new("powershell.exe")
                .creation_flags(CREATE_NO_WINDOW)
                .env("LT_CURRENT_VER", &current_ver)
                .env("LT_CHECK_ONLY", if check_only { "1" } else { "0" })
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn();

            match child {
                Ok(mut proc) => {
                    let mut final_msg: Option<UpdateMsg> = None;
                    if let Some(stdout) = proc.stdout.take() {
                        use std::io::{BufRead, BufReader};
                        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                            let line = line.trim();
                            if line.is_empty() {
                                continue;
                            }
                            if let Some(v) = line.strip_prefix("AVAILABLE:") {
                                final_msg = Some(UpdateMsg::Available(v.to_string()));
                            } else if let Some(s) = line.strip_prefix("STAGE:") {
                                if !check_only {
                                    send(UpdateMsg::Status(s.to_string()));
                                }
                            } else if let Some(p) = line.strip_prefix("PROGRESS:") {
                                if !check_only {
                                    let parts: Vec<&str> = p.split('|').collect();
                                    if parts.len() == 4 {
                                        send(UpdateMsg::Status(format!(
                                            "正在下载 v{} · {}% ({} / {} MB)",
                                            parts[0], parts[1], parts[2], parts[3]
                                        )));
                                    }
                                }
                            } else if let Some(v) = line.strip_prefix("UPTODATE:") {
                                if !check_only {
                                    final_msg = Some(UpdateMsg::Done(format!("已是最新版本 v{v}")));
                                }
                            } else if let Some(v) = line.strip_prefix("LAUNCHED:") {
                                final_msg = Some(UpdateMsg::Done(format!(
                                    "已下载 v{v}，正在自动静默更新并重启…"
                                )));
                            } else if let Some(err) = line.strip_prefix("ERR:") {
                                if !check_only {
                                    final_msg = Some(UpdateMsg::Error(err.to_string()));
                                }
                            }
                        }
                    }
                    let status = proc.wait();
                    if let Some(msg) = final_msg {
                        send(msg);
                    } else if !check_only {
                        let ok = status.map(|s| s.success()).unwrap_or(false);
                        if !ok {
                            send(UpdateMsg::Error("更新失败：网络或权限异常".into()));
                        } else {
                            send(UpdateMsg::Done(format!("已是最新版本 v{current_ver}")));
                        }
                    }
                }
                Err(e) => {
                    if !check_only {
                        send(UpdateMsg::Error(format!("无法启动更新检查：{e}")));
                    }
                }
            }
        }
    });
}

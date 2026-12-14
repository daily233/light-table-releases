param(
    [Parameter(Mandatory = $true)]
    [string]$StageDir,

    [Parameter(Mandatory = $true)]
    [string]$OutputExe,

    [string]$Version = "",
    [string]$SignTool = "",
    [string]$CertPfx = "",
    [string]$CertPassword = ""
)

$ErrorActionPreference = 'Stop'
$csc = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (-not (Test-Path $csc)) {
    throw "未找到 Windows 内置 C# 编译器：$csc"
}

$installerDir = $PSScriptRoot
$nativeRoot = Split-Path -Parent $installerDir
$icon = Join-Path $nativeRoot 'assets\icon.ico'
$certCer = Join-Path $installerDir 'cert\Caspian_CodeSign.cer'

if ([string]::IsNullOrWhiteSpace($Version)) {
    $cargoToml = Get-Content (Join-Path $nativeRoot 'Cargo.toml') -Raw
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        $Version = '2.0.1'
    }
}

function Invoke-CodeSign {
    param([string]$TargetFile)
    if ([string]::IsNullOrWhiteSpace($SignTool) -or [string]::IsNullOrWhiteSpace($CertPfx)) {
        return
    }
    $timestamps = @(
        'http://timestamp.digicert.com',
        'http://timestamp.sectigo.com'
    )
    $signed = $false
    foreach ($ts in $timestamps) {
        & $SignTool sign /fd SHA256 /f $CertPfx /p $CertPassword /tr $ts /td SHA256 /d "LIGHT TABLE v$Version" $TargetFile | Out-Host
        if ($LASTEXITCODE -eq 0) {
            $signed = $true
            break
        }
    }
    if (-not $signed) {
        & $SignTool sign /fd SHA256 /f $CertPfx /p $CertPassword /d "LIGHT TABLE v$Version" $TargetFile | Out-Host
        if ($LASTEXITCODE -ne 0) {
            throw "signtool 签名失败：$TargetFile"
        }
    }
}

foreach ($f in @(
    (Join-Path $StageDir 'LightTable.exe'),
    (Join-Path $StageDir 'libmpv-2.dll'),
    (Join-Path $StageDir '使用说明.txt'),
    $icon,
    $certCer
)) {
    if (-not (Test-Path $f)) {
        throw "打包安装程序缺少必要文件：$f"
    }
}

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("lt-setup-build-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $work | Out-Null

try {
    $asmInfo = Join-Path $work 'GeneratedSetupInfo.cs'
    @"
using System.Reflection;
[assembly: AssemblyVersion("$Version.0")]
[assembly: AssemblyFileVersion("$Version.0")]
[assembly: AssemblyTitle("LIGHT TABLE v$Version 安装程序")]
[assembly: AssemblyProduct("LIGHT TABLE 检片台")]
[assembly: AssemblyDescription("LIGHT TABLE v$Version (Native GPU) 安装与旧版清理程序")]
[assembly: AssemblyCompany("Caspian")]
"@ | Set-Content -Encoding UTF8 $asmInfo

    # 1) 编译并签名 Uninstall.exe
    $uninstExe = Join-Path $work 'Uninstall.exe'
    $unArgs = @(
        '/nologo', '/target:winexe', '/codepage:65001', '/optimize+',
        "/out:$uninstExe", "/win32icon:$icon",
        '/reference:System.dll', '/reference:System.Core.dll', '/reference:System.Drawing.dll',
        '/reference:System.Windows.Forms.dll',
        (Join-Path $installerDir 'Uninstall.cs')
    )
    & $csc @unArgs | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Uninstall.exe 编译失败' }
    Invoke-CodeSign -TargetFile $uninstExe

    # 2) 生成内嵌压缩载荷 payload.zip
    $payloadZip = Join-Path $work 'payload.zip'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [System.IO.Compression.ZipFile]::CreateFromDirectory(
        $StageDir,
        $payloadZip,
        [System.IO.Compression.CompressionLevel]::Optimal,
        $false
    )

    $gac = 'C:\Windows\Microsoft.NET\assembly\GAC_MSIL'
    $refComp = Join-Path $gac 'System.IO.Compression\v4.0_4.0.0.0__b77a5c561934e089\System.IO.Compression.dll'
    $refCompFs = Join-Path $gac 'System.IO.Compression.FileSystem\v4.0_4.0.0.0__b77a5c561934e089\System.IO.Compression.FileSystem.dll'

    # 3) 编译并签名单文件安装包（内嵌 payload.zip + uninstall.exe + caspian.cer）
    $outParent = Split-Path -Parent $OutputExe
    if ($outParent -and -not (Test-Path $outParent)) {
        New-Item -ItemType Directory -Force -Path $outParent | Out-Null
    }
    $setupArgs = @(
        '/nologo', '/target:winexe', '/codepage:65001', '/optimize+',
        "/out:$OutputExe", "/win32icon:$icon",
        "/resource:$payloadZip,payload.zip",
        "/resource:$uninstExe,uninstall.exe",
        "/resource:$certCer,caspian.cer",
        '/reference:System.dll', '/reference:System.Core.dll', '/reference:System.Drawing.dll',
        '/reference:System.Windows.Forms.dll', '/reference:Microsoft.CSharp.dll',
        "/reference:$refComp", "/reference:$refCompFs",
        (Join-Path $installerDir 'Setup.cs'),
        $asmInfo
    )
    & $csc @setupArgs | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Setup.exe 编译失败' }
    Invoke-CodeSign -TargetFile $OutputExe

    $info = Get-Item $OutputExe
    Write-Host ("SETUP OK -> {0} ({1:N1} MB)" -f $info.FullName, ($info.Length / 1MB))
}
finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}

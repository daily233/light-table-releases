@echo off
chcp 65001 >nul
title 信任 Caspian 代码签名证书

set "CER=%~dp0Caspian_CodeSign.cer"
if not exist "%CER%" (
    echo [错误] 找不到同目录下的 Caspian_CodeSign.cer
    pause
    exit /b 1
)

echo ========================================================
echo   正在导入发布者 [Caspian] 代码签名证书 (10年有效期)
echo   导入后，Caspian 签名的 LIGHT TABLE 及后续工具
echo   将显示「已验证发布者: Caspian」，不再报未知发布者。
echo ========================================================
echo.

net session >nul 2>&1
if %errorlevel%==0 (
    echo [管理员模式] 正在写入本机受信任的根证书与发布者存储...
    certutil -addstore -f Root "%CER%"
    certutil -addstore -f TrustedPublisher "%CER%"
    echo.
    echo [完成] 已全系统信任发布者：Caspian（含 UAC 验证）！
) else (
    echo [当前用户模式] 正在写入当前用户的受信任根证书与发布者存储...
    echo 如弹出 Windows 安全警告，请点击「是(Y)」确认信任自己签名的证书。
    echo.
    certutil -user -addstore -f Root "%CER%"
    certutil -user -addstore -f TrustedPublisher "%CER%"
    echo.
    echo [完成] 已为当前用户信任发布者：Caspian！
    echo 提示：如需同时让系统级 UAC 弹窗显示蓝色「已验证发布者」，可右键本脚本选择「以管理员身份运行」再执行一次。
)

echo.
pause

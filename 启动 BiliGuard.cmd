@echo off
setlocal
chcp 65001 >nul
title BiliGuard
pushd "%~dp0" || exit /b 1

if not exist "build\BiliGuard.exe" (
    echo 找不到 build\BiliGuard.exe。请按 README.md 构建 Windows 版本。
    pause
    popd
    exit /b 1
)

set "BILIGUARD_OPEN_BROWSER=1"
if /i "%~1"=="--no-browser" set "BILIGUARD_OPEN_BROWSER=0"

echo BiliGuard: http://127.0.0.1:8765
echo 按 Ctrl+C 停止本次启动的服务。

powershell.exe -NoLogo -NoProfile -Command ^
    "$url = 'http://127.0.0.1:8765';" ^
    "$openBrowser = $env:BILIGUARD_OPEN_BROWSER -eq '1';" ^
    "$waitForApp = { param($url, $openBrowser, $attempts)" ^
    "  for ($i = 0; $i -lt $attempts; $i++) {" ^
    "    try {" ^
    "      $request = [Net.WebRequest]::Create($url + '/api/dashboard');" ^
    "      $request.Proxy = $null; $request.Timeout = 1000; $request.ReadWriteTimeout = 1000;" ^
    "      $response = $request.GetResponse();" ^
    "      try { $reader = [IO.StreamReader]::new($response.GetResponseStream()); $state = ConvertFrom-Json -InputObject ($reader.ReadToEnd()) } finally { $response.Close() };" ^
    "      if ($null -ne $state.account -and $null -ne $state.follow -and $null -ne $state.settings) { if ($openBrowser) { Start-Process $url }; return $true }" ^
    "    } catch {};" ^
    "    if ($i + 1 -lt $attempts) { Start-Sleep -Milliseconds 400 }" ^
    "  }; return $false };" ^
    "if (& $waitForApp $url $openBrowser 1) { exit 0 };" ^
    "$job = $null; if ($openBrowser) { $job = Start-Job -ScriptBlock $waitForApp -ArgumentList $url,$true,25 };" ^
    "try { & '.\build\BiliGuard.exe' -listen '127.0.0.1:8765' -data 'data'; $status = $LASTEXITCODE } finally { if ($job) { Remove-Job $job -Force } };" ^
    "exit $status"

set "BILIGUARD_EXIT=%ERRORLEVEL%"
if not "%BILIGUARD_EXIT%"=="0" (
    echo 启动失败，请查看上方错误。
    pause
)
popd
exit /b %BILIGUARD_EXIT%

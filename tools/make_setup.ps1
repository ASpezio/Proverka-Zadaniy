# Локально («Сделать установщик.bat») и в GitHub Actions — один шаблон NSIS
# и одна, при наличии сертификата уже подписанная, программа в трёх установщиках.
param([switch]$NoPause, [string]$Binary = "", [string]$Nsis = "")
$ErrorActionPreference = "Stop"
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root "dist"
$payload = Join-Path $dist "ProverkaZadaniy.exe"
try {
    if (-not $Binary) { $Binary = Join-Path $root "Проверка заданий.exe" }
    if (-not (Test-Path -LiteralPath $Binary -PathType Leaf)) { throw "Сначала соберите приложение: Собрать.bat" }
    if (-not $Nsis) { $Nsis = (Get-Command makensis -ErrorAction SilentlyContinue).Source }
    if (-not $Nsis) {
        foreach ($base in @("${env:ProgramFiles(x86)}", "$env:ProgramFiles")) {
            if ($base -and (Test-Path "$base\NSIS\makensis.exe")) { $Nsis = "$base\NSIS\makensis.exe"; break }
        }
    }
    if (-not $Nsis) { throw "Для сборки установщиков нужен NSIS 3. Установите его и повторите сборку." }
    $manifest = Join-Path $root "src-tauri/Cargo.toml"
    $version = (Select-String -Path $manifest -Pattern '^version = "(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value
    if (-not $version) { throw "Не найдена версия в Cargo.toml" }
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    $source = (Get-Item -LiteralPath $Binary).FullName
    if ($source -ne $payload) { Copy-Item -LiteralPath $source -Destination $payload -Force }
    $prefix = if ($env:OS -eq "Windows_NT") { "/" } else { "-" }
    $setups = [ordered]@{
        full     = "Proverka-Setup.exe"
        journal  = "Proverka-Journal-Setup.exe"
        checking = "Proverka-Checking-Setup.exe"
    }
    foreach ($edition in $setups.Keys) {
        $target = Join-Path $dist $setups[$edition]
        Write-Host "NSIS: $target ($version)"
        & $Nsis "${prefix}V2" "${prefix}DVERSION=$version" "${prefix}DEDITION=$edition" (Join-Path $PSScriptRoot "setup.nsi")
        if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $target -PathType Leaf)) {
            throw "Не удалось собрать $target (код $LASTEXITCODE)"
        }
    }
    if (-not $env:CI -and -not $NoPause) { Start-Process explorer.exe -ArgumentList "/select,`"$(Join-Path $dist $setups.full)`"" }
} catch {
    Write-Host $_ -ForegroundColor Red
    if (-not $NoPause) { Read-Host "Нажмите Enter" }
    exit 1
}
if (-not $NoPause) { Read-Host "Нажмите Enter" }

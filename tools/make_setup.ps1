# Локально («Сделать установщик.bat») и в GitHub Actions собираем одинаково.
# В CI между -BuildOnly и -Prebuilt подписываются все три программы.
param(
    [switch]$NoPause,
    [switch]$BuildOnly,
    [switch]$Prebuilt,
    [string]$Nsis = ""
)
$ErrorActionPreference = "Stop"
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}
. (Join-Path $PSScriptRoot "editions.ps1")
try {
    if ($Prebuilt -and $BuildOnly) { throw "Нельзя совмещать -Prebuilt и -BuildOnly" }
    if (-not $Prebuilt) { Build-Editions }
    # Не подставлять полный EXE, если отдельный отсутствует или устарел.
    Test-EditionAssets
    if ($BuildOnly) { return }
    if (-not $Nsis) { $Nsis = (Get-Command makensis -ErrorAction SilentlyContinue).Source }
    if (-not $Nsis) {
        foreach ($base in @("${env:ProgramFiles(x86)}", "$env:ProgramFiles")) {
            if ($base -and (Test-Path "$base\NSIS\makensis.exe")) { $Nsis = "$base\NSIS\makensis.exe"; break }
        }
    }
    if (-not $Nsis) { throw "Для сборки установщиков нужен NSIS 3. Установите его и повторите сборку." }
    $prefix = if ($env:OS -eq "Windows_NT") { "/" } else { "-" }
    foreach ($edition in $editions.Keys) {
        $target = Join-Path $dist $editions[$edition].Setup
        Write-Host "NSIS: $target ($editionVersion)"
        & $Nsis "${prefix}V2" "${prefix}DVERSION=$editionVersion" "${prefix}DEDITION=$edition" (Join-Path $PSScriptRoot "setup.nsi")
        if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $target -PathType Leaf)) {
            throw "Не удалось собрать $target (код $LASTEXITCODE)"
        }
    }
    Test-EditionAssets -WithSetups -Report:(-not $env:CI)
    if (-not $env:CI -and -not $NoPause) { Start-Process explorer.exe -ArgumentList "/select,`"$(Join-Path $dist $editions.full.Setup)`"" }
} catch {
    Write-Host $_ -ForegroundColor Red
    if (-not $NoPause) { Read-Host "Нажмите Enter" }
    exit 1
}
if (-not $NoPause) { Read-Host "Нажмите Enter" }

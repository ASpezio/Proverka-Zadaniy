# Общие параметры для сборки и проверки релизов. Не путать состав exe
# (фиксируется Cargo) с начальным режимом полного приложения (NSIS).
$editions = [ordered]@{
    full = @{
        Exe = 'ProverkaZadaniy.exe'; Setup = 'Proverka-Setup.exe'
        Manual = 'ИНСТРУКЦИЯ.md'; Icon = 'src-tauri/icons/icon.ico'
    }
    journal = @{
        Exe = 'Proverka-Journal.exe'; Setup = 'Proverka-Journal-Setup.exe'
        Manual = 'docs/editions/journal.md'; Icon = 'src-tauri/icons/journal/icon.ico'
    }
    checking = @{
        Exe = 'Proverka-Checking.exe'; Setup = 'Proverka-Checking-Setup.exe'
        Manual = 'docs/editions/checking.md'; Icon = 'src-tauri/icons/checking/icon.ico'
    }
}
$project = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $project 'dist'
$manifest = Join-Path $project 'src-tauri/Cargo.toml'
$editionVersion = (Select-String -Path $manifest -Pattern '^version = "(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value
if (-not $editionVersion) { throw 'Не найдена версия в Cargo.toml' }

function Build-Editions {
    if (-not (Get-Command node -ErrorAction SilentlyContinue)) {
        throw 'Для подготовки интерфейса установите Node.js (npm install не нужен).'
    }
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    Push-Location (Join-Path $project 'src-tauri')
    try {
        # Cargo оставляет все три результата по одному пути. Копируем сразу
        # после каждой сборки, последней оставляем стандартную для разработчика.
        foreach ($id in 'journal','checking','full') {
            $flags = @('build','--release','--locked','--target-dir','target')
            if ($id -ne 'full') { $flags += @('--features', "$id-only") }
            Write-Host "Cargo: $id"
            & cargo @flags
            if ($LASTEXITCODE -ne 0) { throw "Сборка $id завершилась с кодом $LASTEXITCODE" }
            Copy-Item -LiteralPath 'target/release/ProverkaZadaniy.exe' -Destination (Join-Path $dist $editions[$id].Exe) -Force
        }
    } finally { Pop-Location }
}

function Test-NativeEdition([string]$Id, [string]$Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 500000 -or $bytes[0] -ne 77 -or $bytes[1] -ne 90) { throw "Не найден Windows EXE: $Path" }
    $code = [Text.Encoding]::UTF8.GetString($bytes)
    foreach ($edition in $editions.Keys) {
        if ($code.Contains("PROVERKA_EDITION=$edition;") -ne ($Id -eq $edition)) {
            throw "Неверная или отсутствующая встроенная метка сборки в $Path (ожидается $Id)"
        }
    }
    # Проверяем также нативные строки модулей, а не только метку и размер.
    if ($code.Contains('--install-subject-runtime') -ne ($Id -ne 'journal')) {
        throw "Неверный состав среды проверки в $Path"
    }
    if ($code.Contains('Журнал изменился. Обновите предпросмотр перед сохранением.') -ne ($Id -ne 'checking')) {
        throw "Неверный состав журнала в $Path"
    }
}

function Test-EditionAssets([switch]$WithSetups, [switch]$Report, [string]$Directory = $dist) {
    $proof = @()
    foreach ($kind in 'Exe','Setup') {
        if ($kind -eq 'Setup' -and -not $WithSetups) { continue }
        $seen = @{}
        foreach ($id in $editions.Keys) {
            $item = Get-Item -LiteralPath (Join-Path $Directory $editions[$id][$kind]) -ErrorAction Stop
            if ($env:OS -eq 'Windows_NT') {
                $v = [Diagnostics.FileVersionInfo]::GetVersionInfo($item.FullName)
                $actualVersion = "$($v.FileMajorPart).$($v.FileMinorPart).$($v.FileBuildPart)"
                if ($actualVersion -ne $editionVersion) { throw "$item имеет версию $actualVersion, ожидалась $editionVersion" }
            }
            $sha = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash
            if ($seen[$sha]) { throw "Одинаковые файлы: $item и $($seen[$sha])" }
            $seen[$sha] = $item.Name
            if ($id -eq 'full') { $fullBytes = $item.Length }
            # Сотни байтов разницы из-за подписи, маркера или заголовка NSIS не считаются.
            $saving = $fullBytes - $item.Length
            if ($id -ne 'full' -and $saving -lt 64KB) { throw "$item не меньше полного файла хотя бы на 64 КиБ: разница $saving байт." }
            if ($kind -eq 'Exe') { Test-NativeEdition -Id $id -Path $item.FullName }
            $proof += [pscustomobject]@{File = $item.Name; Bytes = $item.Length; SavedBytes = $saving; SHA256 = $sha}
        }
    }
    if ($Report) {
        $proof | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Directory 'editions.json') -Encoding UTF8
        $summary = @('### Состав релиза','| Файл | Байт | Экономия, байт | SHA-256 |','|---|---:|---:|---|')
        foreach ($row in $proof) {
            $summary += "| $($row.File) | $($row.Bytes) | $($row.SavedBytes) | $($row.SHA256) |"
        }
        $summary | ForEach-Object { Write-Host $_ }
        if ($env:GITHUB_STEP_SUMMARY) { $summary | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Encoding UTF8 }
    }
}

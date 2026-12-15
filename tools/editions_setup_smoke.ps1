# Чистая одноразовая Windows в GitHub Actions. Удаление приложения затрагивает
# %APPDATA%, поэтому сценарий нельзя запускать на машине преподавателя.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or -not $env:RUNNER_TEMP -or $env:OS -ne 'Windows_NT') {
    throw 'Только для изолированной Windows в GitHub Actions'
}
$dist = Join-Path (Split-Path -Parent $PSScriptRoot) 'dist'
$hash = (Get-FileHash (Join-Path $dist 'ProverkaZadaniy.exe')).Hash
$key = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\ProverkaZadaniy'
foreach ($path in @("HKCU:\$key", "HKLM:\$key", "$env:APPDATA\proverka", "$env:APPDATA\ru.pspu.proverka")) {
    if (Test-Path -LiteralPath $path) { throw "Нужен чистый профиль: найден $path" }
}
$root = Join-Path $env:RUNNER_TEMP ("proverka-editions-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $root | Out-Null
$main = Join-Path $dist 'Proverka-Setup.exe'
$journal = Join-Path $dist 'Proverka-Journal-Setup.exe'
$checking = Join-Path $dist 'Proverka-Checking-Setup.exe'

function Run-Setup([string]$File, [string[]]$Params) {
    $p = Start-Process -FilePath $File -ArgumentList $Params -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "$File завершился с кодом $($p.ExitCode)" }
}

function Assert-Mode([string]$Dir, [string]$Mode) {
    if ([IO.File]::ReadAllText("$Dir\proverka-mode.txt") -cne $Mode) { throw "В $Dir ожидался режим $Mode" }
    if ((Get-FileHash -LiteralPath "$Dir\Проверка заданий.exe").Hash -ne $hash) { throw "В $Dir программа отличается от общего EXE" }
}

function Remove-TestInstall([string]$Dir) {
    Run-Setup "$Dir\Удалить.exe" @('/S', "_?=$Dir")
    if ((Test-Path "$Dir\proverka-mode.txt") -or (Test-Path "$Dir\Проверка заданий.exe")) {
        throw "После удаления остались файлы программы в $Dir"
    }
}

# Существующая установка до появления режимов: другой установщик не сужает её.
$first = Join-Path $root 'Программа 1'
Run-Setup $main @('/S', "/D=$first")
Assert-Mode $first full
Remove-Item -LiteralPath "$first\proverka-mode.txt"
Run-Setup $journal @('/S', "/D=$first")
Assert-Mode $first full
Remove-TestInstall $first

# Профиль переключён вручную, данные не в %APPDATA%. Ни общий установщик,
# ни альтернативный вариант не должны сбросить переключение или путь.
$second = Join-Path $root 'Программа 2'
$data = Join-Path $root 'data'
Run-Setup $journal @('/S', "/DATA=$data", "/D=$second")
Assert-Mode $second journal
[IO.File]::WriteAllText("$data\profile-mode.txt", 'checking')
[IO.File]::WriteAllText("$data\journal.json", '{"version":2,"groups":[]}')
$before = (Get-FileHash "$data\journal.json").Hash
foreach ($file in @($main, $checking)) {
    Run-Setup $file @('/S')
    Assert-Mode $second journal
    if ([IO.File]::ReadAllText("$second\data_location.txt") -ne $data -or
        [IO.File]::ReadAllText("$data\profile-mode.txt") -cne 'checking' -or
        (Get-FileHash "$data\journal.json").Hash -ne $before) { throw 'Изменены путь, режим профиля или журнал' }
}
$relocated = Join-Path $root 'Новая папка'
Run-Setup $main @('/S', "/D=$relocated")
Assert-Mode $relocated journal
if ([IO.File]::ReadAllText("$relocated\data_location.txt") -ne $data) { throw 'Потерян путь к данным при смене папки программы' }
Remove-TestInstall $relocated

# До первого запуска профиль ещё не создан. Даже в этом случае выбор сохраняется.
$third = Join-Path $root 'Программа 3'
Run-Setup $checking @('/S', "/D=$third")
Assert-Mode $third checking
Run-Setup $main @('/S', "/D=$third")
Assert-Mode $third checking
Remove-TestInstall $third

# Программу удаляли, но прежний профиль сохранили. Даже без записи в реестре
# специальный установщик не переводит старого пользователя в другой режим.
$saved = Join-Path $env:APPDATA 'proverka'
New-Item -ItemType Directory -Force $saved | Out-Null
[IO.File]::WriteAllText("$saved\settings.json", '{"onboarded":true}')
$fourth = Join-Path $root 'Старый профиль'
Run-Setup $checking @('/S', "/D=$fourth")
Assert-Mode $fourth full
if ([IO.File]::ReadAllText("$saved\settings.json") -cne '{"onboarded":true}') { throw 'Изменены сохранённые настройки профиля' }
Remove-TestInstall $fourth
Write-Host 'Общий EXE, три варианта, обновление без потери режима и журнала: OK'

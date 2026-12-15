# Удаление приложения затрагивает %APPDATA%. Только одноразовая виртуальная
# машина Windows в GitHub Actions, никогда не компьютер преподавателя.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not $env:RUNNER_TEMP -or $env:OS -ne 'Windows_NT') {
    throw 'Только для изолированной Windows в GitHub Actions'
}
. (Join-Path $PSScriptRoot 'editions.ps1')
Test-EditionAssets -WithSetups -Report
$key = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\ProverkaZadaniy'
foreach ($path in @("HKCU:\$key", "HKLM:\$key", "$env:APPDATA\proverka", "$env:APPDATA\ru.pspu.proverka")) {
    if (Test-Path -LiteralPath $path) { throw "Нужен чистый профиль: найден $path" }
}
$root = Join-Path $env:RUNNER_TEMP ("proverka-editions-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $root | Out-Null
$links = @('DesktopDirectory','Programs') | ForEach-Object {
    Join-Path ([Environment]::GetFolderPath($_)) 'Проверка заданий.lnk'
}

foreach ($link in $links) {
    if (Test-Path -LiteralPath $link) { throw "Нужен чистый профиль: найден старый ярлык $link" }
}

# WScript.Shell.CreateShortcut может вернуть новый пустой объект вместо чтения
# существующего .lnk. Открываем именно файл в Unicode, только для чтения.
# Не вызываем Resolve (поиск перемещённого EXE) или Save (изменение ярлыка).
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

public static class EditionShortcut {
    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    class ShellLink {}

    [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellLinkW {
        [PreserveSig] int GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path,
            int capacity, IntPtr findData, uint flags);
        // Порядок методов в таблице IShellLinkW из shobjidl_core.h.
        void GetIDList(out IntPtr list); void SetIDList(IntPtr list);
        void GetDescription(IntPtr text, int capacity); void SetDescription(IntPtr text);
        void GetWorkingDirectory(IntPtr text, int capacity); void SetWorkingDirectory(IntPtr text);
        void GetArguments(IntPtr text, int capacity); void SetArguments(IntPtr text);
        void GetHotkey(out ushort key); void SetHotkey(ushort key);
        void GetShowCmd(out int show); void SetShowCmd(int show);
        [PreserveSig] int GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path,
            int capacity, out int index);
    }

    public static void Check(string file, string expectedTarget, string expectedIcon) {
        var link = new ShellLink();
        try {
            ((IPersistFile)link).Load(file, 0); // STGM_READ
            var reader = (IShellLinkW)link;
            var target = new StringBuilder(1024);
            var icon = new StringBuilder(1024);
            int index;
            int pathResult = reader.GetPath(target, target.Capacity, IntPtr.Zero, 0);
            int iconResult = reader.GetIconLocation(icon, icon.Capacity, out index);
            if (pathResult != 0 || iconResult != 0 || index != 0 ||
                !string.Equals(target.ToString(), expectedTarget, StringComparison.OrdinalIgnoreCase) ||
                !string.Equals(icon.ToString().Trim('"'), expectedIcon, StringComparison.OrdinalIgnoreCase)) {
                throw new InvalidOperationException(string.Format(
                    "{0}: путь '{1}' (0x{2:X8}), значок '{3},{4}' (0x{5:X8}); ожидались '{6}', '{7},0'",
                    file, target, pathResult, icon, index, iconResult, expectedTarget, expectedIcon));
            }
        } finally { Marshal.ReleaseComObject(link); }
    }
}
'@

# Значки файлов программы и установщиков должны различаться в Проводнике.
Add-Type -AssemblyName System.Drawing
foreach ($kind in 'Exe','Setup') {
    $seen = @{}
    foreach ($id in $editions.Keys) {
        $path = Join-Path $dist $editions[$id][$kind]
        $icon = [Drawing.Icon]::ExtractAssociatedIcon($path)
        if (-not $icon) { throw "Нет встроенного значка: $path" }
        $bitmap = $icon.ToBitmap()
        $buffer = [IO.MemoryStream]::new()
        try {
            $bitmap.Save($buffer, [Drawing.Imaging.ImageFormat]::Png)
            $buffer.Position = 0
            $imageHash = (Get-FileHash -InputStream $buffer).Hash
            if ($seen[$imageHash]) { throw "Одинаковые значки: $path и $($seen[$imageHash])" }
            $seen[$imageHash] = $path
        } finally { $buffer.Dispose(); $bitmap.Dispose(); $icon.Dispose() }
    }
}

function Run-Setup([string]$File, [string[]]$Params) {
    $p = Start-Process -FilePath $File -ArgumentList $Params -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "$File завершился с кодом $($p.ExitCode)" }
}

function Install-Edition([string]$Id, [string]$Dir, [string]$Seed, [string[]]$Params) {
    $spec = $editions[$Id]
    Run-Setup (Join-Path $dist $spec.Setup) $Params
    # Маркер — только прежнее предпочтение для полной версии. Сравнить его
    # одного недостаточно: проверяем точный EXE, справку и ярлыки.
    if ([IO.File]::ReadAllText("$Dir\proverka-mode.txt") -cne $Seed) { throw "В $Dir ожидался маркер $Seed" }
    $app = "$Dir\Проверка заданий.exe"
    if ((Get-FileHash -LiteralPath $app).Hash -ne (Get-FileHash (Join-Path $dist $spec.Exe)).Hash) { throw "Установлен не $($spec.Exe)" }
    if ((Get-FileHash "$Dir\ИНСТРУКЦИЯ.md").Hash -ne (Get-FileHash (Join-Path $project $spec.Manual)).Hash) { throw "Чужая справка в $Dir" }
    $extra = Get-ChildItem -LiteralPath $Dir -Recurse -File -Filter '*.exe' | Where-Object { $_.FullName -notin $app,"$Dir\Удалить.exe" }
    if ($extra) { throw "Лишние EXE: $extra" }
    $icon = $app
    if ($Id -ne 'full') {
        $icon = Join-Path $Dir ([IO.Path]::ChangeExtension($spec.Exe, 'ico'))
        if ((Get-FileHash $icon).Hash -ne (Get-FileHash (Join-Path $project $spec.Icon)).Hash) { throw "Не тот значок $icon" }
    }
    if (Get-ChildItem -LiteralPath $Dir -File -Filter 'Proverka-*.ico' | Where-Object { $_.FullName -ne $icon }) {
        throw 'Остался значок другой сборки'
    }
    $reg = Get-ItemProperty "HKCU:\$key"
    if ($reg.InstallLocation -ne $Dir -or $reg.Edition -ne $Id -or $reg.DisplayIcon -ne "$icon,0") { throw "Неверная запись об установке $Id" }
    foreach ($link in $links) {
        if (-not (Test-Path -LiteralPath $link -PathType Leaf)) { throw "Нет ярлыка $link" }
        [EditionShortcut]::Check($link, $app, $icon)
    }
    Write-Host "$Id в $Dir, маркер $Seed, данные установки и ярлыки: OK"
}

function Remove-TestInstall([string]$Dir) {
    Run-Setup "$Dir\Удалить.exe" @('/S', "_?=$Dir")
    foreach ($item in $links + @("$Dir\proverka-mode.txt", "$Dir\Проверка заданий.exe", "$Dir\Proverka-Journal.ico", "$Dir\Proverka-Checking.ico")) {
        if (Test-Path -LiteralPath $item) { throw "После удаления остался $item" }
    }
}

# Старая установка без маркера режима. Переходим на журнал и обратно.
$first = Join-Path $root 'Программа 1'
Install-Edition full $first full @('/S', "/D=$first")
Remove-Item -LiteralPath "$first\proverka-mode.txt"
Install-Edition journal $first full @('/S', "/D=$first")
Install-Edition full $first full @('/S')
Remove-TestInstall $first

# Обновление тем же установщиком, замена на другой вариант и возврат в полную.
# Ни один не должен изменить режим профиля, журнал, сессию или путь к ним.
$second = Join-Path $root 'Программа 2'
$data = Join-Path $root 'data'
Install-Edition journal $second journal @('/S', "/DATA=$data", "/D=$second")
[IO.File]::WriteAllText("$data\profile-mode.txt", 'checking')
[IO.File]::WriteAllText("$data\journal.json", '{"version":2,"groups":[]}')
[IO.File]::WriteAllText("$data\session.json", '{"works":[]}')
$before = @(Get-ChildItem -LiteralPath $data -File | Get-FileHash)
foreach ($id in 'journal','checking','checking','full') {
    Install-Edition $id $second journal @('/S')
    if ([IO.File]::ReadAllText("$second\data_location.txt") -ne $data) { throw 'Изменён путь к данным' }
    foreach ($file in $before) {
        if ((Get-FileHash -LiteralPath $file.Path).Hash -ne $file.Hash) { throw "Изменён профиль $($file.Path)" }
    }
}
$relocated = Join-Path $root 'Новая папка'
Install-Edition full $relocated journal @('/S', "/D=$relocated")
if ([IO.File]::ReadAllText("$relocated\data_location.txt") -ne $data) { throw 'Потерян путь к данным при смене папки программы' }
Remove-TestInstall $relocated

# Даже до первого запуска начальный выбор сохраняется при возврате к полной.
$third = Join-Path $root 'Программа 3'
Install-Edition checking $third checking @('/S', "/D=$third")
Install-Edition full $third checking @('/S', "/D=$third")
Remove-TestInstall $third

# Сохранённый профиль без записи в реестре. Установщик не меняет его настройки.
$saved = Join-Path $env:APPDATA 'proverka'
New-Item -ItemType Directory -Force $saved | Out-Null
[IO.File]::WriteAllText("$saved\settings.json", '{"onboarded":true}')
$fourth = Join-Path $root 'Старый профиль'
Install-Edition checking $fourth full @('/S', "/D=$fourth")
if ([IO.File]::ReadAllText("$saved\settings.json") -cne '{"onboarded":true}') { throw 'Изменены сохранённые настройки профиля' }
Remove-TestInstall $fourth
Write-Host 'Три разных EXE, чистая установка, замена, обновление и возврат без потери профиля: OK'

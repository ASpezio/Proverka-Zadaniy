# Проверяем именно содержимое NSIS, в том числе невыбранные секции.
# Запускать после make_setup.ps1 до подписи установщиков (EXE уже подписаны).
param([string]$SevenZip = '7z')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'editions.ps1')
Test-EditionAssets -WithSetups
if ($SevenZip -eq '7z' -and -not (Get-Command 7z -ErrorAction SilentlyContinue) -and $env:ProgramFiles) {
    $SevenZip = Join-Path $env:ProgramFiles '7-Zip\7z.exe'
}
$temp = Join-Path ([IO.Path]::GetTempPath()) ('pv-archive-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $temp | Out-Null
try {
    foreach ($id in $editions.Keys) {
        $spec = $editions[$id]
        $out = Join-Path $temp $id
        & $SevenZip x -tNSIS -y "-o$out" (Join-Path $dist $spec.Setup) | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "Не удалось распаковать $($spec.Setup)" }
        $expected = @{
            'Проверка заданий.exe' = Join-Path $dist $spec.Exe
            'ИНСТРУКЦИЯ.md' = Join-Path $project $spec.Manual
        }
        if ($id -ne 'full') {
            $expected[[IO.Path]::ChangeExtension($spec.Exe,'ico')] = Join-Path $project $spec.Icon
        }
        foreach ($name in $expected.Keys) {
            $actual = Get-FileHash -LiteralPath (Join-Path $out $name)
            if ($actual.Hash -ne (Get-FileHash -LiteralPath $expected[$name]).Hash) {
                throw "$id содержит не тот файл $name"
            }
        }
        foreach ($entry in Get-ChildItem -LiteralPath $out -Recurse -File -Force) {
            if ($entry.DirectoryName -eq $out) {
                if ($expected.ContainsKey($entry.Name)) { continue }
                if ($entry.Name -eq 'allusers.flag' -and !$entry.Length) { continue }
                if ($entry.Name -eq 'Удалить.exe' -and $entry.Length -lt 512KB) { continue }
            }
            if ($entry.DirectoryName -eq (Join-Path $out '$PLUGINSDIR') -and
                    $entry.Name -in 'nsDialogs.dll','System.dll','UserInfo.dll','nsExec.dll','modern-wizard.bmp' -and
                    $entry.Length -lt 512KB) { continue }
            throw "В архиве $id есть лишний файл: $entry"
        }
        Write-Host "$($spec.Setup): только $($spec.Exe), его справка, оформление и файлы NSIS"
    }
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force
}

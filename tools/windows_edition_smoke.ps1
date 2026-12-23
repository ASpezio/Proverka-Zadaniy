# Только на одноразовой Windows GitHub Actions, без данных преподавателя.
# WebView2 150+ игнорирует флаги окружения у elevated-процессов.
# Используем штатное дерево доступности окна, не включаем сетевую отладку.
# https://github.com/MicrosoftEdge/WebView2Feedback/issues/5645
param([string] $Dist = 'dist')
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_ACTIONS -ne 'true' -or !$env:RUNNER_TEMP -or ![Environment]::UserInteractive) {
    throw 'Тест предназначен только для временной интерактивной Windows GitHub Actions.'
}

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class EditionWindow {
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int L, T, R, B; }
    delegate bool Visit(IntPtr h, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit visit, IntPtr param);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder text, int count);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder text, int count);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out Rect r);
    public static string Candidates { get; private set; }
    public static IntPtr Find(uint pid, string expectedTitle) { return FindMin(pid, expectedTitle, 900, 550); }
    public static IntPtr FindMin(uint pid, string expectedTitle, int minWidth, int minHeight) {
        var result = IntPtr.Zero;
        int count = 0;
        bool nativeModal = false;
        var log = new StringBuilder();
        bool ok = EnumWindows((h, _) => {
            uint owner;
            if (GetWindowThreadProcessId(h, out owner) == 0 || owner != pid) return true;
            var title = new StringBuilder(256);
            var cls = new StringBuilder(128);
            GetWindowText(h, title, title.Capacity);
            GetClassName(h, cls, cls.Capacity);
            bool shown = IsWindowVisible(h);
            Rect r;
            bool large = GetClientRect(h, out r) && r.R >= minWidth && r.B >= minHeight;
            if (shown && cls.ToString() == "#32770") nativeModal = true;
            log.AppendFormat("0x{0:X} [{1}] visible={2} size={3}x{4} title='{5}'; ",
                h.ToInt64(), cls, shown, r.R, r.B, title);
            if (shown && large && title.ToString() == expectedTitle &&
                !cls.ToString().EndsWith("-sic", StringComparison.OrdinalIgnoreCase)) {
                result = h;
                count++;
            }
            return true;
        }, IntPtr.Zero);
        Candidates = "pid=" + pid + " matches=" + count + " modal=" + nativeModal + " " + log;
        return ok && count == 1 && !nativeModal ? result : IntPtr.Zero;
    }
}
'@

function Read-Controls([IntPtr] $Hwnd) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Hwnd)
    $cache = [System.Windows.Automation.CacheRequest]::new()
    $cache.Add([System.Windows.Automation.AutomationElement]::NameProperty)
    $cache.Add([System.Windows.Automation.AutomationElement]::AutomationIdProperty)
    $cache.Add([System.Windows.Automation.AutomationElement]::ControlTypeProperty)
    $cache.Add([System.Windows.Automation.AutomationElement]::IsOffscreenProperty)
    $active = $cache.Activate()
    try {
        foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition)) {
            $p = $item.Cached
            if ($p.IsOffscreen -or (!$p.Name -and !$p.AutomationId)) { continue }
            [PSCustomObject]@{ Name = ([string]$p.Name -replace '\s+', ' ').Trim()
                Id = $p.AutomationId; Role = $p.ControlType.ProgrammaticName }
        }
    } finally { $active.Dispose() }
}

# Нативное окно чата проверяется отдельно от Chromium/devserver: кнопка,
# одно окно с правильным заголовком, доступный ввод и повторное открытие.
function Open-Assistant([IntPtr] $Hwnd) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Hwnd)
    $id = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::AutomationIdProperty, 'chatGlobalBtn')
    $name = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, 'Написать ИИ')
    $cond = [System.Windows.Automation.OrCondition]::new($id, $name)
    $button = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
    if (!$button) { throw 'Не найдена кнопка Написать ИИ' }
    $pattern = $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    ([System.Windows.Automation.InvokePattern]$pattern).Invoke()
}
function Wait-Assistant([int] $PidToFind) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 40) {
        $h = [EditionWindow]::FindMin($PidToFind, 'Проверка заданий — Диалог с ИИ', 360, 380)
        if ($h -ne [IntPtr]::Zero) {
            try {
                $c = @(Read-Controls $h)
                if (($c.Id -contains 'composer') -or ($c.Role -contains 'ControlType.Edit' -and
                    ($c.Id -contains 'send' -or $c.Name -contains 'Отправить'))) { return $h }
            } catch {}
        }
        Start-Sleep -Milliseconds 300
    }
    throw "Нативное окно ИИ не готово или их несколько: $([EditionWindow]::Candidates)"
}

function Test-Screen([string] $Mode, [string] $File, [string] $Title) {
    $temp = Join-Path $env:RUNNER_TEMP ("pv-edition-$Mode-" + [Guid]::NewGuid())
    $data = Join-Path $temp 'Данные'
    $exe = Join-Path $temp 'Проверка заданий.exe'
    New-Item -ItemType Directory -Path $data | Out-Null
    Copy-Item -LiteralPath (Join-Path $Dist $File) -Destination $exe
    [IO.File]::WriteAllText((Join-Path $temp 'portable.txt'), '')
    $settings = @{
        onboarded = $true; updates = @{mode = 'manual'}
        sound = $false; animations = $false
    } | ConvertTo-Json -Compress
    [IO.File]::WriteAllText((Join-Path $data 'settings.json'), $settings)
    $launch = [Diagnostics.ProcessStartInfo]::new($exe)
    $launch.UseShellExecute = $false
    $launch.WorkingDirectory = $temp
    foreach ($key in 'SIGN_PFX_BASE64', 'SIGN_PFX_PASSWORD', 'GH_TOKEN', 'GITHUB_TOKEN',
        'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS', 'WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER') {
        $launch.EnvironmentVariables.Remove($key)
    }
    $launch.EnvironmentVariables['WEBVIEW2_USER_DATA_FOLDER'] = Join-Path $temp 'webview'
    $p = [Diagnostics.Process]::Start($launch)
    $last = 'Главное окно ещё не найдено'
    try {
        $wait = [Diagnostics.Stopwatch]::StartNew()
        while ($wait.Elapsed.TotalSeconds -lt 60) {
            if ($p.HasExited) { throw "$File завершился раньше времени: $($p.ExitCode)" }
            $hwnd = [EditionWindow]::Find($p.Id, $Title)
            if ($hwnd -eq [IntPtr]::Zero) { Start-Sleep -Milliseconds 300; continue }
            try { $controls = @(Read-Controls $hwnd) }
            catch { $last = "UI Automation: $($_.Exception.Message)"; Start-Sleep -Milliseconds 300; continue }
            $names = @($controls | Where-Object Name | Select-Object -ExpandProperty Name -Unique)
            $buttons = @($controls | Where-Object { $_.Role -eq 'ControlType.Button' })
            $selects = @($controls | Where-Object { $_.Role -eq 'ControlType.ComboBox' })
            $journalNav = $buttons.Name -match '^(?:\d+\s*)?Журнал группы(?:\s*\d+)?$'
            $checkNav = $buttons.Name -match '^(?:\d+\s*)?(?:Проверка|Нейросеть и MCP|Работы студентов)(?:\s*\d+)?$'
            $addGroup = $buttons.Id -contains 'jNewGroup' -or $buttons.Name -contains 'Добавить группу'
            $excel = $buttons.Id -contains 'jImp' -or $buttons.Name -match '^Из Excel(?:…|\.{3})?$'
            $photo = $buttons.Id -contains 'photoTaskBtn' -or $buttons.Name -match '^Задание с фото(?:…|\.{3})?$'
            $semester = $selects.Id -contains 'addTaskSemester' -or $selects.Name -contains 'Семестр для новых заданий'
            $last = "Элементы окна: $($names -join ' | ')"
            # Не закрываем неожиданное окно «Добро пожаловать» или ошибку:
            # основная страница должна быть доступна без вмешательства теста.
            if ($names -match '^(Запускаю приложение|Добро пожаловать)' -or $controls.Id -contains 'frOk') {
                Start-Sleep -Milliseconds 300
                continue
            }
            $ready = if ($Mode -eq 'journal') {
                $journalNav -and $addGroup -and $excel -and !$checkNav -and !$photo -and !$semester
            } else {
                $checkNav -and $photo -and $semester -and ($names -contains 'Задания и ответы') -and
                    !$journalNav -and !$addGroup -and !$excel
            }
            if ($ready) {
                Write-Host "${File}: $([EditionWindow]::Candidates)"
                Write-Host $last
                $assistantButton = $buttons.Id -contains 'chatGlobalBtn' -or $buttons.Name -contains 'Написать ИИ'
                if ($Mode -eq 'journal') {
                    if ($assistantButton) { throw 'Кнопка ИИ осталась в journal-only' }
                } else {
                    if (!$assistantButton) { throw 'Кнопка ИИ отсутствует в checking-only' }
                    Open-Assistant $hwnd
                    $chat = Wait-Assistant $p.Id
                    Open-Assistant $hwnd
                    $again = Wait-Assistant $p.Id
                    if ($again -ne $chat) { throw 'Повторное открытие создало другое окно чата' }
                    Write-Host 'OK: окно ИИ открывается и повторно используется'
                }
                return
            }
            Start-Sleep -Milliseconds 300
        }
        throw "$File не показал нужный экран. $([EditionWindow]::Candidates) $last"
    } finally {
        if (!$p.HasExited) {
            if ($p.CloseMainWindow()) { [void]$p.WaitForExit(1500) }
            if (!$p.HasExited) { $p.Kill(); $p.WaitForExit() }
        }
        $p.Dispose()
    }
}

Test-Screen 'journal' 'Proverka-Journal.exe' 'Журнал группы'
Test-Screen 'checking' 'Proverka-Checking.exe' 'Проверка заданий'

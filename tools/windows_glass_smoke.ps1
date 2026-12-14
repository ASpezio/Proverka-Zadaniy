# Запускать только на пустой виртуальной машине GitHub, без данных преподавателя.
# Стенд меняет цвет собственного окна позади приложения. Он не снимает рабочий
# стол или содержимое работ: GetPixel берёт один пиксель на пустом поле листа.
param(
    [string] $Exe = 'src-tauri/target/release/ProverkaZadaniy.exe',
    [string] $Out = 'glass-proof'
)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true') {
    throw 'Тест предназначен только для временного Windows runner GitHub.'
}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
if (![Environment]::UserInteractive -or [Windows.Forms.SystemInformation]::HighContrast) {
    throw 'На этой машине нет интерактивного рабочего стола с обычной контрастностью. Альфа-канал не проверен.'
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class GlassProbe {
    struct Rect { public int L,T,R,B; }
    struct Pt { public int X,Y; }
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref Pt p);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Pt p);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint flag);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    delegate bool Visit(IntPtr h, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit visit, IntPtr param);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, System.Text.StringBuilder text, int count);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, System.Text.StringBuilder name, int count);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern int GetPixel(IntPtr dc, int x, int y);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int d, uint flags);
    static string ClassName(IntPtr h) {
        var name = new System.Text.StringBuilder(128);
        GetClassName(h, name, name.Capacity);
        return name.ToString();
    }
    public static string Describe(IntPtr h) => $"0x{h.ToInt64():X}[{ClassName(h)}]";
    public static string Candidates { get; private set; }
    public static IntPtr FindMain(uint pid) {
        // Single-instance control windows (-sic) can be returned as the process's main handle.
        var log = new System.Text.StringBuilder();
        IntPtr found = IntPtr.Zero;
        int matches = 0;
        bool ok = EnumWindows((h, _) => {
            if (GetWindowThreadProcessId(h, out uint owner) == 0 || owner != pid) return true;
            var title = new System.Text.StringBuilder(256);
            GetWindowText(h, title, title.Capacity);
            bool visible = IsWindowVisible(h);
            bool sized = GetClientRect(h, out Rect r) && r.R >= 900 && r.B >= 550;
            log.Append($"{Describe(h)} visible={visible} size={r.R}x{r.B} title='{title}'; ");
            if (visible && sized && title.ToString() == "Проверка заданий" &&
                !ClassName(h).EndsWith("-sic", StringComparison.OrdinalIgnoreCase)) {
                found = h;
                matches++;
            }
            return true;
        }, IntPtr.Zero);
        Candidates = $"pid={pid} enum={ok} matches={matches} {log}";
        return ok && matches == 1 ? found : IntPtr.Zero;
    }
    public static void CloseMain(IntPtr h, uint pid) {
        if (h != IntPtr.Zero && GetWindowThreadProcessId(h, out uint owner) != 0 && owner == pid)
            PostMessage(h, 0x0010, IntPtr.Zero, IntPtr.Zero); // WM_CLOSE
    }
    public static void Place(IntPtr app, IntPtr panel, int w, int h) {
        // Keep our two windows together, above shell notifications, without activating either.
        IntPtr topmost = new IntPtr(-1);
        const uint flags = 0x210; // SWP_NOACTIVATE | SWP_NOOWNERZORDER
        if (!SetWindowPos(panel, topmost, 0, 0, w, h, flags) ||
            !SetWindowPos(app, topmost, 10, 10, w - 20, h - 20, flags) ||
            !SetWindowPos(panel, app, 0, 0, w, h, flags))
            throw new Exception("Cannot place the synthetic background.");
    }
    public static int Pixel(IntPtr app, IntPtr panel) {
        Rect r;
        if (!GetClientRect(app, out r) || r.R < 900 || r.B < 550)
            throw new Exception("No visible application client area.");
        // 252 CSS px of navigation + 16 px of the blank left sheet margin.
        // The right margin may contain a scrollbar or extend beyond the screen.
        Pt p = new Pt { X = (int)(268 * GetDpiForWindow(app) / 96), Y = r.B * 7 / 10 };
        if (p.X < 0 || p.X >= r.R || !ClientToScreen(app, ref p))
            throw new Exception("Cannot map the client sample to the screen.");
        IntPtr hit = WindowFromPoint(p), root = GetAncestor(hit, 2), behind = GetWindow(app, 2);
        string info = $"client={r.R}x{r.B} dpi={GetDpiForWindow(app)} screen=({p.X},{p.Y}) " +
            $"hit={Describe(hit)} root={Describe(root)} next={Describe(behind)}";
        // A transparent hit-test can reach the synthetic panel. Require both
        // visible windows, actual screen coverage and the exact GW_HWNDNEXT.
        if (!IsWindowVisible(app) || !IsWindowVisible(panel) || behind != panel ||
            !GetWindowRect(panel, out Rect bg) || p.X < bg.L || p.X >= bg.R || p.Y < bg.T || p.Y >= bg.B ||
            (root != app && root != panel))
            throw new Exception("No unobstructed test surface. " + info);
        Console.WriteLine(info);
        IntPtr dc = GetDC(IntPtr.Zero);
        try {
            int rgb = GetPixel(dc, p.X, p.Y);
            if (rgb == -1) throw new Exception("DWM sample unavailable.");
            return rgb;
        } finally { ReleaseDC(IntPtr.Zero, dc); }
    }
}
'@

$dir = Join-Path $env:RUNNER_TEMP ("glass-" + [guid]::NewGuid())
$data = Join-Path $dir 'Данные'
$bin = Join-Path $dir 'ProverkaZadaniy.exe'
New-Item -ItemType Directory -Path $data -Force | Out-Null
New-Item -ItemType Directory -Path $Out -Force | Out-Null
Copy-Item -LiteralPath $Exe -Destination $bin
New-Item -ItemType File -Path (Join-Path $dir 'portable.txt') | Out-Null
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $dir 'webview'
# Сравниваем координаты WebView2 и физические пиксели экрана без DPI-виртуализации.
$oldDpi = [GlassProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
if ($oldDpi -eq [IntPtr]::Zero) { throw 'Не удалось определить систему координат экрана.' }
$screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$form = [Windows.Forms.Form]::new()
$form.FormBorderStyle = 'None'
$form.ShowInTaskbar = $false
$form.StartPosition = 'Manual'
$form.Bounds = $screen

function Wait-Panel([int]$Duration) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($timer.ElapsedMilliseconds -lt $Duration) {
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 25
    }
}
function Read-Color([IntPtr]$Handle, [Drawing.Color]$Color) {
    $form.BackColor = $Color
    $form.Refresh()
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        Wait-Panel 100
        [GlassProbe]::Place($Handle, $form.Handle, $screen.Width, $screen.Height)
        Wait-Panel 300
        try {
            $rgb = [GlassProbe]::Pixel($Handle, $form.Handle)
            Write-Host "$Style effects=$Effects stage=$stage RGB=$rgb"
            return [Drawing.ColorTranslator]::FromWin32($rgb)
        } catch {
            Write-Host "$Style effects=$Effects stage=$stage attempt=$attempt $($_.Exception.Message)"
            if ($attempt -eq 3) { throw }
        }
    }
}
function Test-Style([string]$Style, [bool]$Effects) {
    @{
        onboarded = $true; sound = $false; animations = $false; updates = @{ mode = 'manual' }
        look_style = $Style; theme = 'paper'; perf = @{ effects = $Effects }
        ui = @{ glass_percent = 24 }
    } | ConvertTo-Json | Set-Content (Join-Path $data 'settings.json') -Encoding utf8NoBOM
    $p = Start-Process -FilePath $bin -WorkingDirectory $dir -PassThru
    $stage = 'startup'
    $hwnd = [IntPtr]::Zero
    try {
        $wait = [Diagnostics.Stopwatch]::StartNew()
        do {
            [Windows.Forms.Application]::DoEvents()
            Start-Sleep -Milliseconds 200
            $p.Refresh()
            $hwnd = [GlassProbe]::FindMain($p.Id)
            if ($p.HasExited -or $wait.Elapsed.TotalSeconds -gt 45) { throw "Нет главного окна: $Style. $([GlassProbe]::Candidates)" }
        } until ($hwnd -ne [IntPtr]::Zero)
        Write-Host ([GlassProbe]::Candidates)
        Write-Host "$Style effects=$Effects app=$([GlassProbe]::Describe($hwnd)) panel=$([GlassProbe]::Describe($form.Handle))"
        [GlassProbe]::Place($hwnd, $form.Handle, $screen.Width, $screen.Height)
        # Не оставляем форму без обработки сообщений на пороге тайм-аута Windows.
        Wait-Panel 5000
        $stage = 'black'
        $black = Read-Color $hwnd Black
        $stage = 'white'
        $white = Read-Color $hwnd White
        $stage = 'repeat-black'
        $repeat = Read-Color $hwnd Black
        $stage = 'stability'
        $delta = [Math]::Round((($white.R - $black.R) + ($white.G - $black.G) + ($white.B - $black.B)) / 3, 1)
        if ([Math]::Abs($repeat.R - $black.R) -gt 3 -or [Math]::Abs($repeat.G - $black.G) -gt 3 -or
            [Math]::Abs($repeat.B - $black.B) -gt 3 -or $black.R -lt 120) {
            throw "Пиксель нестабилен либо приложение ещё не запустилось: $Style."
        }
        [PSCustomObject]@{ style = $Style; effects = $Effects; black = $black.ToArgb().ToString("X8")
            white = $white.ToArgb().ToString("X8"); delta = $delta }
    } catch {
        $detail = "$Style effects=$Effects stage=$stage app=$([GlassProbe]::Describe($hwnd)) panel=$([GlassProbe]::Describe($form.Handle)) screen=$screen " +
            "$($_.Exception.Message) $($_.ScriptStackTrace)"
        $detail | Set-Content (Join-Path $Out 'probe-error.txt')
        Write-Host $detail
        throw
    } finally {
        if (!$p.HasExited) {
            [GlassProbe]::CloseMain($hwnd, $p.Id)
            if (!$p.WaitForExit(5000)) { $p.Kill(); $p.WaitForExit() }
        }
        $p.Dispose()
    }
}

try {
    $form.Show()
    $cases = @(Test-Style notebook $true; Test-Style liquid $true; Test-Style liquid $false)
    $cases | Format-Table
    $cases | ConvertTo-Json | Set-Content (Join-Path $Out 'measurements.json')
    # Карта замеров: три ряда (классика, Liquid Glass, эффекты отключены);
    # слева цвет над чёрным фоном, справа — над белым, без снимков экрана.
    $bmp = [Drawing.Bitmap]::new(2, 3)
    for ($i = 0; $i -lt 3; $i++) {
        $bmp.SetPixel(0, $i, [Drawing.Color]::FromArgb([Convert]::ToInt32($cases[$i].black, 16)))
        $bmp.SetPixel(1, $i, [Drawing.Color]::FromArgb([Convert]::ToInt32($cases[$i].white, 16)))
    }
    $bmp.Save((Join-Path $Out 'swatches.png'), [Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    if ([Math]::Abs($cases[0].delta) -gt 3 -or [Math]::Abs($cases[2].delta) -gt 3) {
        throw 'Цвет подложки виден при отключённой прозрачности.'
    }
    if ($cases[1].delta -lt 35 -or $cases[1].delta -gt 85) {
        throw 'Не подтверждено прохождение фона сквозь WebView2 (ожидается около 61 из 255).'
    }
} finally {
    $form.Dispose()
    [void][GlassProbe]::SetThreadDpiAwarenessContext($oldDpi)
}

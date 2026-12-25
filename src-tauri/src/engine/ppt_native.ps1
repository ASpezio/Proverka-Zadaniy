# In-memory script for inbox Windows PowerShell (Desktop/.NET Framework).
# The desktop passes only data in the environment. No Office activation/opening.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

function Assert-CurrentSlide($app, $deck, $source, [int]$count) {
    if ($null -ne $app.ActiveProtectedViewWindow) { exit 22 }
    if ($null -eq $deck -or $null -eq $app.ActivePresentation) { exit 23 }
    # Ordinal equality deliberately fails closed on case-sensitive directories.
    if (-not [string]::Equals([string]$deck.FullName, $source, [StringComparison]::Ordinal) -or
        -not [string]::Equals([string]$app.ActivePresentation.FullName, $source, [StringComparison]::Ordinal)) { exit 23 }
    if ([int]$deck.Saved -ne -1) { exit 24 }
    if ([bool]$deck.Permission.Enabled) { exit 22 }
    if (-not [bool]$deck.IsFullyDownloaded) { exit 26 }
    if ([int]$deck.Slides.Count -ne $count) { exit 25 }
}

function Assert-Hash($file, $digest) {
    if ($file.Length -le 0 -or $file.Length -gt (64MB)) { exit 26 }
    $file.Position = 0
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $actual = [BitConverter]::ToString($sha.ComputeHash($file)).Replace('-','') }
    finally { $sha.Dispose() }
    if (-not [string]::Equals($actual, $digest, [StringComparison]::OrdinalIgnoreCase)) { exit 25 }
    $file.Position = 0
}

function Assert-PassivePackage($file) {
    $null = [Reflection.Assembly]::Load('System.IO.Compression, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089')
    $archive = [IO.Compression.ZipArchive]::new($file,[IO.Compression.ZipArchiveMode]::Read,$true)
    try {
        $parts = $archive.Entries
        if ($parts.Count -gt 12000 -or $null -eq $archive.GetEntry('ppt/presentation.xml')) { exit 27 }
        $limits = [Xml.XmlReaderSettings]::new()
        $limits.DtdProcessing = [Xml.DtdProcessing]::Prohibit
        $limits.XmlResolver = $null
        $limits.MaxCharactersInDocument = 2MB
        $declared = $false
        $budget = 12MB
        $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
        foreach ($part in $parts) {
            $name = $part.FullName
            if (-not $seen.Add($name) -or $name -match '(?i)(^|/)(activeX|macrosheets|externalLinks|webExtensions)(/|$)|vbaProject|oleObject|\.bin$') { exit 27 }
            $types = $name -ceq '[Content_Types].xml'
            if (-not $types -and -not $name.EndsWith('.rels',[StringComparison]::OrdinalIgnoreCase)) { continue }
            if ($part.Length -gt (2MB) -or $part.Length -gt $budget) { exit 27 }
            $budget -= $part.Length
            $stream = $part.Open()
            try {
                $reader = [Xml.XmlReader]::Create($stream,$limits)
                try {
                    while ($reader.Read()) {
                        if ($reader.NodeType -ne [Xml.XmlNodeType]::Element) { continue }
                        if ($types) {
                            $type = [string]$reader.GetAttribute('ContentType')
                            if ($type -match '(?i)macroEnabled|vbaProject|activeX|oleObject|webExtension') { exit 27 }
                            if ($reader.LocalName -ceq 'Override' -and
                                $reader.GetAttribute('PartName') -ceq '/ppt/presentation.xml' -and
                                $type -ceq 'application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml') { $declared = $true }
                        } elseif ($reader.LocalName -ceq 'Relationship') {
                            $mode = [string]$reader.GetAttribute('TargetMode')
                            $target = [string]$reader.GetAttribute('Target')
                            if (($mode -and $mode -ine 'Internal') -or -not $target -or $target -match '^([a-zA-Z][a-zA-Z0-9+.-]*:|//)' -or $target.Contains('\')) { exit 27 }
                        }
                    }
                } finally { $reader.Dispose() }
            } finally { $stream.Dispose() }
        }
        if (-not $declared) { exit 27 }
    } finally { $archive.Dispose() }
}

try {
    $source = [IO.Path]::GetFullPath($env:PV_PPT_SOURCE)
    $page = [int]$env:PV_PPT_SLIDE
    $count = [int]$env:PV_PPT_COUNT
    try { $app = [Runtime.InteropServices.Marshal]::GetActiveObject('PowerPoint.Application') } catch { exit 21 }
    if ($null -eq $app) { exit 21 }
    if ($null -ne $app.ActiveProtectedViewWindow) { exit 22 }
    try { $deck = $app.ActivePresentation } catch { exit 23 }
    Assert-CurrentSlide $app $deck $source $count
    # Hold the same local file (no delete sharing). Do not obtain write access or
    # decrypt vault documents. Recheck the opened bytes and the saved deck after export.
    $file = [IO.File]::Open($source, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
    try {
        Assert-Hash $file $env:PV_PPT_HASH
        try { Assert-PassivePackage $file } catch { exit 27 }
        $w = [double]$deck.PageSetup.SlideWidth
        $h = [double]$deck.PageSetup.SlideHeight
        if ($w -le 0 -or $h -le 0 -or [double]::IsNaN($w+$h) -or [double]::IsInfinity($w+$h)) { exit 28 }
        $scale = 1920 / [Math]::Max($w,$h)
        $width = [Math]::Max(1,[int][Math]::Round($w*$scale))
        $height = [Math]::Max(1,[int][Math]::Round($h*$scale))
        Assert-CurrentSlide $app $deck $source $count
        $slide = $deck.Slides.Item($page)
        $null = $slide.Export($env:PV_PPT_OUT,'PNG',$width,$height)
        Assert-CurrentSlide $app $deck $source $count
        Assert-Hash $file $env:PV_PPT_HASH
    } finally { $file.Dispose() }
    exit 0
} catch { exit 28 }

<#
.SYNOPSIS
    Synchronizes all 36 KellerSystems project repositories from SYSTEMS & CREATIONS into
    OVERVIEW-OF-KELLERSYSTEMS, recalculates all language/Markdown/byte metrics and
    the per-project leaderboard, updates every stats section in README.md, and pushes to GitHub.
#>
[CmdletBinding()]
param(
    [string]$SourceDir = "C:\Users\lukas\Downloads\SYSTEMS & CREATIONS",
    [string]$DestDir = "C:\Users\lukas\Downloads\OVERVIEW-OF-KELLERSYSTEMS",
    [string]$CommitMessage = "sync: update KellerSystems ecosystem & language stats",
    [switch]$SkipMirror,
    [switch]$NoPush
)

$ErrorActionPreference = "Stop"
$inv = [System.Globalization.CultureInfo]::InvariantCulture

Write-Host "==========================================================" -ForegroundColor Cyan
Write-Host "   KELLERSYSTEMS OVERVIEW SYNCHRONIZER & METRICS ENGINE   " -ForegroundColor Cyan
Write-Host "==========================================================" -ForegroundColor Cyan

if (-not (Test-Path -LiteralPath $SourceDir)) {
    Write-Error "Source directory not found: $SourceDir"
}

if (-not (Test-Path -LiteralPath $DestDir)) {
    New-Item -ItemType Directory -Path $DestDir -Force | Out-Null
}

$excludeProjectNames = @('_git-sync', 'design-atlas-plugin', 'roblox-game', 'JEPA', 'kirk', 'PeqNP')
$excludeDirs = @('.git', 'target', 'target-*', 'node_modules', '.venv', 'venv', 'env', '.keller', 'dist', 'build', 'obj', 'bin', 'vendor', 'benchmarks', '.z3', 'tmp_audit', '_git-sync', 'design-atlas-plugin', 'roblox-game', '.idea', '.vscode')
$excludeFiles = @('.git', '*.pdb', '*.iso', '*.exe', '*.dll', '*.so', '*.dylib', '*.wasm', '*.bin', '*.db', '*.db-wal', '*.db-shm', '*.pyc', '*.coverage')

# 1. Discover all non-reparse-point project repositories (using -LiteralPath for [OS]/[COMM]/etc.)
$projects = Get-ChildItem -LiteralPath $SourceDir -Directory | Where-Object {
    $_.Name -notin $excludeProjectNames -and
    -not ($_.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -and
    (Test-Path -LiteralPath (Join-Path $_.FullName ".git"))
} | Sort-Object Name

if (-not $SkipMirror) {
    Write-Host "[1/4] Mirroring $($projects.Count) project directories..." -ForegroundColor Yellow
    foreach ($proj in $projects) {
        $cleanName = $proj.Name -replace '^\[(ARCHIVE|COMM|OS|PoC|PoK)\]\s+', ''
        $pSource = $proj.FullName
        $pDest = Join-Path $DestDir $cleanName
        robocopy $pSource $pDest /MIR /XD $excludeDirs /XF $excludeFiles /R:1 /W:1 /NFL /NDL /NJH /NJS /NC /NS /NP | Out-Null
        if ($LASTEXITCODE -ge 8) {
            throw "robocopy failed for '$($proj.Name)' -> '$cleanName' with exit code $LASTEXITCODE"
        }
    }
} else {
    Write-Host "[1/4] Skipping mirror (-SkipMirror specified)..." -ForegroundColor Yellow
}

Write-Host "[2/4] Recalculating Language, Markdown, Byte & Leaderboard Metrics..." -ForegroundColor Yellow

$detailLangMap = @{
    '.rs'     = 'Rust'
    '.py'     = 'Python'
    '.md'     = 'Markdown'
    '.js'     = 'JavaScript'
    '.mjs'    = 'JavaScript'
    '.ts'     = 'TypeScript'
    '.tsx'    = 'TypeScript'
    '.c'      = 'C / C++'
    '.h'      = 'C / C++'
    '.cpp'    = 'C / C++'
    '.hpp'    = 'C / C++'
    '.ino'    = 'C / C++'
    '.sh'     = 'Shell'
    '.ps1'    = 'PowerShell'
    '.sol'    = 'Solidity'
    '.circom' = 'Circom'
}

$boardMap = @{
    'Rust'       = 'Rust'
    'Python'     = 'Python'
    'Markdown'   = 'Markdown'
    'JavaScript' = 'JS/TS'
    'TypeScript' = 'JS/TS'
    'C / C++'    = 'C/C++'
    'Shell'      = 'Other'
    'PowerShell' = 'Other'
    'Solidity'   = 'Other'
    'Circom'     = 'Other'
}

$excludePattern = '\\(\.git|target|target-[^\\]+|node_modules|\.venv|venv|env|\.keller|dist|build|obj|bin|vendor|benchmarks|\.z3|tmp_audit)\\'

$langStats = @{}
foreach ($k in @('Rust', 'Python', 'Markdown', 'JavaScript', 'TypeScript', 'C / C++', 'Shell', 'PowerShell', 'Solidity', 'Circom')) {
    $langStats[$k] = @{ Files = 0; Lines = 0L; Bytes = 0L }
}

$totalFiles = 0
$totalLines = 0L
$totalBytes = 0L

$destProjects = Get-ChildItem -LiteralPath $DestDir -Directory | Where-Object { $_.Name -ne '.git' } | Sort-Object Name
$projCount = $destProjects.Count

$projStats = foreach ($p in $destProjects) {
    $counts = @{ Rust = 0L; Python = 0L; Markdown = 0L; 'JS/TS' = 0L; 'C/C++' = 0L; Other = 0L; Total = 0L; Files = 0 }
    $pFiles = Get-ChildItem -LiteralPath $p.FullName -Recurse -File -ErrorAction SilentlyContinue | Where-Object {
        $detailLangMap.ContainsKey($_.Extension.ToLowerInvariant()) -and ($_.FullName -notmatch $excludePattern)
    }
    foreach ($f in $pFiles) {
        $detailCat = $detailLangMap[$f.Extension.ToLowerInvariant()]
        $boardCat = $boardMap[$detailCat]
        $lines = [long][System.IO.File]::ReadAllLines($f.FullName).Count
        $bytes = [long]$f.Length

        $langStats[$detailCat].Files += 1
        $langStats[$detailCat].Lines += $lines
        $langStats[$detailCat].Bytes += $bytes

        $counts[$boardCat] += $lines
        $counts.Total += $lines
        $counts.Files += 1

        $totalFiles += 1
        $totalLines += $lines
        $totalBytes += $bytes
    }
    [PSCustomObject]@{
        Project  = $p.Name
        Total    = $counts.Total
        Rust     = $counts.Rust
        Python   = $counts.Python
        Markdown = $counts.Markdown
        JSTS     = $counts['JS/TS']
        CCpp     = $counts['C/C++']
        Other    = $counts.Other
    }
}

$sortedProj = $projStats | Sort-Object Total -Descending

function Fmt([long]$n) {
    if ($n -eq 0) { return "-" }
    return $n.ToString("N0", $inv)
}

function FmtInt([long]$n) {
    return $n.ToString("N0", $inv)
}

function Pct([double]$part, [double]$whole, [int]$decimals = 2) {
    if ($whole -le 0) { return 0.0 }
    return [math]::Round(($part / $whole) * 100.0, $decimals)
}

function FmtPct([double]$val, [int]$decimals = 2) {
    return $val.ToString("F$decimals", $inv) + "%"
}

function FmtMB([long]$bytes) {
    return ([double]$bytes / 1MB).ToString("F2", $inv) + " MB"
}

function MakeBar([double]$pct, [int]$maxWidth = 36, [double]$maxPct = 100.0) {
    if ($maxPct -le 0) { $maxPct = 100.0 }
    $blocks = [int][math]::Round(($pct / $maxPct) * $maxWidth)
    if ($blocks -lt 1 -and $pct -gt 0) { return [string][char]0x258F } # thin left block
    if ($blocks -le 0) { return "" }
    return ([string][char]0x2588) * $blocks
}

# Total LOC badge string (e.g. ~650k)
$totalLocK = [math]::Round($totalLines / 1000.0)
$badgeTotalLoc = "~$($totalLocK)k"

$rustPct1     = Pct $langStats['Rust'].Lines     $totalLines 1
$pythonPct1   = Pct $langStats['Python'].Lines   $totalLines 1
$markdownPct1 = Pct $langStats['Markdown'].Lines $totalLines 1
$cppPct1      = Pct $langStats['C / C++'].Lines  $totalLines 1

$headerBlock = @"
<!-- HEADER_STATS_START -->
> Central repository and comprehensive technology portfolio indexing all $projCount **KellerSystems** engineering projects.

[![Total Projects](https://img.shields.io/badge/Projects-$projCount-blue.svg?style=flat-square)](#-project-index)
[![Rust](https://img.shields.io/badge/Rust-$($rustPct1.ToString('F1',$inv))%25_(LOC)-DEA584.svg?style=flat-square&logo=rust)](#-language-distribution)
[![Python](https://img.shields.io/badge/Python-$($pythonPct1.ToString('F1',$inv))%25_(LOC)-3572A5.svg?style=flat-square&logo=python)](#-language-distribution)
[![Markdown](https://img.shields.io/badge/Markdown-$($markdownPct1.ToString('F1',$inv))%25_(LOC)-083fa1.svg?style=flat-square&logo=markdown)](#-language-distribution)
[![C / C++](https://img.shields.io/badge/C%20%2F%20C%2B%2B-$($cppPct1.ToString('F1',$inv))%25_(LOC)-f34b7d.svg?style=flat-square&logo=c%2B%2B)](#-language-distribution)
[![Lines of Code](https://img.shields.io/badge/Total_LOC-$badgeTotalLoc-success.svg?style=flat-square)](#-detailed-code-metrics)
<!-- HEADER_STATS_END -->
"@

# Build ASCII bar charts
$otherLocLines = $langStats['Shell'].Lines + $langStats['PowerShell'].Lines + $langStats['Solidity'].Lines + $langStats['Circom'].Lines
$locChartRows = @(
    @{ Label = 'Rust';          Lines = $langStats['Rust'].Lines }
    @{ Label = 'Python';        Lines = $langStats['Python'].Lines }
    @{ Label = 'Markdown';      Lines = $langStats['Markdown'].Lines }
    @{ Label = 'JavaScript';    Lines = $langStats['JavaScript'].Lines }
    @{ Label = 'TypeScript';    Lines = $langStats['TypeScript'].Lines }
    @{ Label = 'C / C++';       Lines = $langStats['C / C++'].Lines }
    @{ Label = 'Shell / Other'; Lines = $otherLocLines }
) | Sort-Object { $_.Lines } -Descending

$maxLocPct = ($locChartRows | ForEach-Object { Pct $_.Lines $totalLines 2 } | Measure-Object -Maximum).Maximum
$locChartSb = [System.Text.StringBuilder]::new()
foreach ($r in $locChartRows) {
    $p = Pct $r.Lines $totalLines 2
    $bar = MakeBar $p 36 $maxLocPct
    $locLabel = "($(FmtInt $r.Lines) LOC)"
    $line = "{0,-13} {1,-38} {2,6}% {3,13}" -f $r.Label, $bar, $p.ToString("F2", $inv), $locLabel
    [void]$locChartSb.AppendLine($line)
}

# Programming languages by bytes (excluding Markdown, matching GitHub Linguist bar)
$codeBytes = $totalBytes - $langStats['Markdown'].Bytes
$lingOtherBytes = $langStats['C / C++'].Bytes + $langStats['Shell'].Bytes + $langStats['PowerShell'].Bytes + $langStats['Solidity'].Bytes + $langStats['Circom'].Bytes
$lingRows = @(
    @{ Label = 'Rust';        Bytes = $langStats['Rust'].Bytes }
    @{ Label = 'Python';      Bytes = $langStats['Python'].Bytes }
    @{ Label = 'JavaScript';  Bytes = $langStats['JavaScript'].Bytes }
    @{ Label = 'TypeScript';  Bytes = $langStats['TypeScript'].Bytes }
    @{ Label = 'Shell / C++'; Bytes = $lingOtherBytes }
) | Sort-Object { $_.Bytes } -Descending

$maxLingPct = ($lingRows | ForEach-Object { Pct $_.Bytes $codeBytes 2 } | Measure-Object -Maximum).Maximum
$lingChartSb = [System.Text.StringBuilder]::new()
foreach ($r in $lingRows) {
    $p = Pct $r.Bytes $codeBytes 2
    $bar = MakeBar $p 28 $maxLingPct
    $mbLabel = "($(FmtMB $r.Bytes))"
    $line = "{0,-13} {1,-30} {2,6}% {3,10}" -f $r.Label, $bar, $p.ToString("F2", $inv), $mbLabel
    [void]$lingChartSb.AppendLine($line)
}

$chartsBlock = @"
<!-- LANG_CHARTS_START -->
### 1. By Lines of Code (LOC) — Source Code & Markdown Documentation
``````
$($locChartSb.ToString().TrimEnd())
``````

### 2. By GitHub Linguist (Programming Languages Bar)
``````
$($lingChartSb.ToString().TrimEnd())
``````
<!-- LANG_CHARTS_END -->
"@

# Build Detailed Code & Docs Metrics table
$detailDefs = @(
    @{ Key = 'Rust';       Label = '🦀 Rust' }
    @{ Key = 'Python';     Label = '🐍 Python' }
    @{ Key = 'Markdown';   Label = '📝 Markdown (Docs / Specs)' }
    @{ Key = 'JavaScript'; Label = '⚡ JavaScript' }
    @{ Key = 'TypeScript'; Label = '🔷 TypeScript' }
    @{ Key = 'C / C++';    Label = '⚙️ C / C++ & Firmware' }
    @{ Key = 'Shell';      Label = '🐚 Shell Scripts' }
    @{ Key = 'PowerShell'; Label = '💻 PowerShell' }
    @{ Key = 'Solidity';   Label = '💎 Solidity' }
    @{ Key = 'Circom';     Label = '🔒 Circom (ZK-SNARKs)' }
)

$dtSb = [System.Text.StringBuilder]::new()
[void]$dtSb.AppendLine("<!-- DETAILED_METRICS_START -->")
[void]$dtSb.AppendLine("| Language / Type | Files | Lines of Code (LOC) | % of Lines | Source Size (MB) | % of Bytes |")
[void]$dtSb.AppendLine("|:----------------|:-----:|:-------------------:|:----------:|:----------------:|:----------:|")
foreach ($d in ($detailDefs | Sort-Object { $langStats[$_.Key].Lines } -Descending)) {
    $s = $langStats[$d.Key]
    $lPct = FmtPct (Pct $s.Lines $totalLines 2) 2
    $bPct = FmtPct (Pct $s.Bytes $totalBytes 2) 2
    [void]$dtSb.AppendLine("| **$($d.Label)** | $(FmtInt $s.Files) | $(FmtInt $s.Lines) | $lPct | $(FmtMB $s.Bytes) | $bPct |")
}
[void]$dtSb.AppendLine("| **Total** | **$(FmtInt $totalFiles)** | **$(FmtInt $totalLines)** | **100.0%** | **$(FmtMB $totalBytes)** | **100.0%** |")
[void]$dtSb.Append("<!-- DETAILED_METRICS_END -->")

# Build Leaderboard table
$lbSb = [System.Text.StringBuilder]::new()
[void]$lbSb.AppendLine("<!-- LEADERBOARD_START -->")
[void]$lbSb.AppendLine("## 🏆 Project Size Leaderboard (by LOC)")
[void]$lbSb.AppendLine("")
[void]$lbSb.AppendLine("> Ranked from largest to smallest by total Lines of Code (excluding vendored dependencies, build artifacts, and external benchmark suites).")
[void]$lbSb.AppendLine("")
[void]$lbSb.AppendLine("| Rank | Project | Total LOC | 🦀 Rust | 🐍 Python | 📝 Markdown | ⚡ JS / TS | ⚙️ C / C++ | 🌐 Other |")
[void]$lbSb.AppendLine("|:----:|:--------|----------:|--------:|----------:|------------:|-----------:|-----------:|---------:|")

$rank = 1
foreach ($row in $sortedProj) {
    $medal = switch ($rank) { 1 { "🥇 1" } 2 { "🥈 2" } 3 { "🥉 3" } default { "$rank" } }
    $pLink = "[$($row.Project)](./$([Uri]::EscapeDataString($row.Project)))"
    [void]$lbSb.AppendLine("| $medal | **$pLink** | **$(Fmt $row.Total)** | $(Fmt $row.Rust) | $(Fmt $row.Python) | $(Fmt $row.Markdown) | $(Fmt $row.JSTS) | $(Fmt $row.CCpp) | $(Fmt $row.Other) |")
    $rank++
}
[void]$lbSb.Append("<!-- LEADERBOARD_END -->")

$readmePath = Join-Path $DestDir "README.md"
if (Test-Path -LiteralPath $readmePath) {
    $readme = [System.IO.File]::ReadAllText($readmePath, [System.Text.UTF8Encoding]::new($false))

    if ($readme -match '(?s)<!-- HEADER_STATS_START -->.*?<!-- HEADER_STATS_END -->') {
        $readme = [regex]::Replace($readme, '(?s)<!-- HEADER_STATS_START -->.*?<!-- HEADER_STATS_END -->', $headerBlock.TrimEnd())
    }
    if ($readme -match '(?s)<!-- LANG_CHARTS_START -->.*?<!-- LANG_CHARTS_END -->') {
        $readme = [regex]::Replace($readme, '(?s)<!-- LANG_CHARTS_START -->.*?<!-- LANG_CHARTS_END -->', $chartsBlock.TrimEnd())
    }
    if ($readme -match '(?s)<!-- DETAILED_METRICS_START -->.*?<!-- DETAILED_METRICS_END -->') {
        $readme = [regex]::Replace($readme, '(?s)<!-- DETAILED_METRICS_START -->.*?<!-- DETAILED_METRICS_END -->', $dtSb.ToString().TrimEnd())
    }
    if ($readme -match '(?s)<!-- LEADERBOARD_START -->.*?<!-- LEADERBOARD_END -->') {
        $readme = [regex]::Replace($readme, '(?s)<!-- LEADERBOARD_START -->.*?<!-- LEADERBOARD_END -->', $lbSb.ToString().TrimEnd())
    }

    [System.IO.File]::WriteAllText($readmePath, $readme, [System.Text.UTF8Encoding]::new($false))
}

Write-Host "  Total Projects: $projCount | Files: $(FmtInt $totalFiles) | LOC: $(FmtInt $totalLines) | Size: $(FmtMB $totalBytes)" -ForegroundColor Green

if ($NoPush) {
    Write-Host "[3/4] Skipping git commit/push (-NoPush specified)." -ForegroundColor Yellow
    exit 0
}

Write-Host "[3/4] Staging Git Changes..." -ForegroundColor Yellow
git -C $DestDir add -A

$status = git -C $DestDir status --porcelain
if ($status) {
    Write-Host "[4/4] Committing & Pushing to GitHub..." -ForegroundColor Yellow
    git -C $DestDir commit -m "$CommitMessage [$(Get-Date -Format 'yyyy-MM-dd HH:mm')]"
    git -C $DestDir push origin main
    Write-Host "`nSuccessfully pushed to GitHub: https://github.com/KELLERBABG/OVERVIEW-OF-KELLERSYSTEMS" -ForegroundColor Green
} else {
    Write-Host "No changes detected. Working tree clean." -ForegroundColor Cyan
}

<#
.SYNOPSIS
    Synchronizes all project repositories from SYSTEMS & CREATIONS into
    OVERVIEW-OF-KELLERSYSTEMS, recalculates language/Markdown metrics and
    the per-project leaderboard, updates README.md, and pushes to GitHub.
#>
[CmdletBinding()]
param(
    [string]$SourceDir = "C:\Users\lukas\Downloads\SYSTEMS & CREATIONS",
    [string]$DestDir = "C:\Users\lukas\Downloads\OVERVIEW-OF-KELLERSYSTEMS",
    [string]$CommitMessage = "sync: update KellerSystems ecosystem & language stats"
)

$ErrorActionPreference = "Stop"

Write-Host "==========================================================" -ForegroundColor Cyan
Write-Host "   KELLERSYSTEMS OVERVIEW SYNCHRONIZER & METRICS ENGINE   " -ForegroundColor Cyan
Write-Host "==========================================================" -ForegroundColor Cyan

if (-not (Test-Path $SourceDir)) {
    Write-Error "Source directory not found: $SourceDir"
}

if (-not (Test-Path $DestDir)) {
    New-Item -ItemType Directory -Path $DestDir -Force | Out-Null
}

$excludeDirs = @('.git', 'target', 'target-*', 'node_modules', '.venv', 'venv', 'env', '.keller', 'dist', 'build', 'obj', 'bin', 'vendor', 'benchmarks', '.z3', 'tmp_audit', '_git-sync', 'design-atlas-plugin', 'roblox-game', '.idea', '.vscode')
$excludeFiles = @('.git', '*.pdb', '*.iso', '*.exe', '*.dll', '*.so', '*.dylib', '*.wasm', '*.bin', '*.db', '*.db-wal', '*.db-shm', '*.pyc', '*.coverage')

# 1. Discover all projects
$projects = Get-ChildItem -Path $SourceDir -Directory | Where-Object { 
    $_.Name -notin @('_git-sync', 'design-atlas-plugin', 'roblox-game') -and (Test-Path (Join-Path $_.FullName ".git"))
}

Write-Host "[1/4] Mirroring $($projects.Count) project directories..." -ForegroundColor Yellow

foreach ($proj in $projects) {
    $pSource = $proj.FullName
    $pDest = Join-Path $DestDir $proj.Name
    robocopy $pSource $pDest /MIR /XD $excludeDirs /XF $excludeFiles /R:1 /W:1 /NFL /NDL /NJH /NJS /NC /NS /NP | Out-Null
}

Write-Host "[2/4] Recalculating Language, Markdown & Project Leaderboard..." -ForegroundColor Yellow

$langMap = @{
    '.rs' = 'Rust'
    '.py' = 'Python'
    '.md' = 'Markdown'
    '.c' = 'C/C++'
    '.h' = 'C/C++'
    '.cpp' = 'C/C++'
    '.hpp' = 'C/C++'
    '.ino' = 'C/C++'
    '.ts' = 'JS/TS'
    '.tsx' = 'JS/TS'
    '.js' = 'JS/TS'
    '.mjs' = 'JS/TS'
    '.sol' = 'Other'
    '.circom' = 'Other'
    '.sh' = 'Other'
    '.ps1' = 'Other'
}
$excludePattern = '\\(\.git|target|target-[^\\]+|node_modules|\.venv|venv|env|\.keller|dist|build|obj|bin|vendor|benchmarks|\.z3|tmp_audit)\\'

$destProjects = Get-ChildItem -Path $DestDir -Directory | Where-Object { $_.Name -ne '.git' }
$projStats = foreach ($p in $destProjects) {
    $counts = @{ Rust = 0; Python = 0; Markdown = 0; 'JS/TS' = 0; 'C/C++' = 0; Other = 0; Total = 0; Files = 0 }
    $pFiles = Get-ChildItem -Path $p.FullName -Recurse -File -ErrorAction SilentlyContinue | Where-Object {
        $langMap.ContainsKey($_.Extension.ToLower()) -and ($_.FullName -notmatch $excludePattern)
    }
    foreach ($f in $pFiles) {
        $cat = $langMap[$f.Extension.ToLower()]
        $lines = [System.IO.File]::ReadAllLines($f.FullName).Count
        $counts[$cat] += $lines
        $counts.Total += $lines
        $counts.Files += 1
    }
    [PSCustomObject]@{
        Project = $p.Name
        Total = $counts.Total
        Rust = $counts.Rust
        Python = $counts.Python
        Markdown = $counts.Markdown
        JSTS = $counts['JS/TS']
        CCpp = $counts['C/C++']
        Other = $counts.Other
    }
}

$sortedProj = $projStats | Sort-Object Total -Descending

function Fmt($n) {
    if ($n -eq 0) { return "-" }
    return $n.ToString("N0", [System.Globalization.CultureInfo]::InvariantCulture)
}

$sb = [System.Text.StringBuilder]::new()
[void]$sb.AppendLine("<!-- LEADERBOARD_START -->")
[void]$sb.AppendLine("## 🏆 Project Size Leaderboard (by LOC)")
[void]$sb.AppendLine("")
[void]$sb.AppendLine("> Ranked from largest to smallest by total Lines of Code (excluding vendored dependencies, build artifacts, and external benchmark suites).")
[void]$sb.AppendLine("")
[void]$sb.AppendLine("| Rank | Project | Total LOC | 🦀 Rust | 🐍 Python | 📝 Markdown | ⚡ JS / TS | ⚙️ C / C++ | 🌐 Other |")
[void]$sb.AppendLine("|:----:|:--------|----------:|--------:|----------:|------------:|-----------:|-----------:|---------:|")

$rank = 1
foreach ($row in $sortedProj) {
    $medal = switch ($rank) { 1 { "🥇 1" } 2 { "🥈 2" } 3 { "🥉 3" } default { "$rank" } }
    $pLink = "[$($row.Project)](./$([Uri]::EscapeDataString($row.Project)))"
    [void]$sb.AppendLine("| $medal | **$pLink** | **$(Fmt $row.Total)** | $(Fmt $row.Rust) | $(Fmt $row.Python) | $(Fmt $row.Markdown) | $(Fmt $row.JSTS) | $(Fmt $row.CCpp) | $(Fmt $row.Other) |")
    $rank++
}
[void]$sb.Append("<!-- LEADERBOARD_END -->")

$readmePath = Join-Path $DestDir "README.md"
if (Test-Path $readmePath) {
    $readme = Get-Content -Path $readmePath -Raw -Encoding utf8
    if ($readme -match '(?s)<!-- LEADERBOARD_START -->.*?<!-- LEADERBOARD_END -->') {
        $readme = [regex]::Replace($readme, '(?s)<!-- LEADERBOARD_START -->.*?<!-- LEADERBOARD_END -->', $sb.ToString())
        Set-Content -Path $readmePath -Value $readme -Encoding utf8
    }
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

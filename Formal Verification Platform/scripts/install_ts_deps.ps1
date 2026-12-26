<#
.SYNOPSIS
    Install the lockfile dependencies of the TypeScript benchmark corpora.

.DESCRIPTION
    `benchmarks/repos/` is git-ignored, so a fresh checkout has the corpus source
    but no `node_modules`. The TypeScript verifier types framework callbacks from
    the declarations an installed compiler would load (`.d.ts` in `node_modules`,
    `@types/*` and `tsconfig.json` `types`/`typeRoots`), so a corpus has to be
    installed at exactly the versions its lockfile pins.

    For every repository the package manager is chosen from the lockfile present
    in that directory:

        pnpm-lock.yaml       pnpm install --frozen-lockfile --ignore-scripts
        package-lock.json    npm ci --ignore-scripts
        npm-shrinkwrap.json  npm ci --ignore-scripts
        yarn.lock            yarn install --frozen-lockfile
        bun.lock / bun.lockb bun install --frozen-lockfile

    Install scripts are skipped: they fetch funding banners, download binaries or
    run framework code generators, none of which matter for a run that only reads
    the installed `.d.ts` files, and they are the least reproducible part of an
    install.

    Two properties of real-world corpora are handled generically, without knowing
    which repository they come from:

      * A `package.json` may pin a package manager that is not the one the
        lockfile belongs to (or a different version of it). pnpm refuses to run
        such a tree ("This project is configured to use <other manager>"), so the
        pin is removed from `package.json` for the duration of the install and the
        original bytes are restored afterwards. The script reports the pin and the
        manager it used instead.

      * A `package.json` `workspaces` field is ignored by pnpm 10+ (it wants a
        `pnpm-workspace.yaml`), and without one its `workspace:*` dependencies
        cannot be linked. When no workspace file exists, a temporary
        `pnpm-workspace.yaml` is derived from the `workspaces` patterns and
        removed again after the install.

    Frozen semantics: the first attempt always uses the frozen form of the
    selected manager (`--frozen-lockfile`, `npm ci`). A corpus installed with a
    different resolver can have a lockfile whose workspace importers pnpm cannot
    validate, and then `--frozen-lockfile` fails with `ERR_PNPM_LOCKFILE_*`; only
    in that case the script retries without frozen, prints the reason and records
    it in the summary. The tracked lockfile is restored byte-identically either
    way, so the install state never depends on a rewritten lockfile.

    If that non-frozen retry hits `ERR_PNPM_UNEXPECTED_PKG_CONTENT_IN_STORE` (a
    shared pnpm store can already hold the same tarball under another name, which
    pnpm's store content check rejects for aliased packages), the script retries
    once more with only that check disabled for this install and says so in the
    output; the versions still come from the tracked lockfile.

    Idempotency: a successful install writes `node_modules/.keller-ts-install.json`
    with the manager and the SHA-256 of the manifest and the lockfile. A later run
    with matching hashes reports the repository as already installed and does not
    touch `node_modules`. Nothing is deleted: an existing tree is reused by the
    selected manager (`npm ci` rebuilds its own tree, which is npm's frozen
    semantic, and that is reported).

    A corpus whose `engines` pin (Node or the package manager itself) cannot be
    satisfied by this host is reported as blocked with the exact requirement, and
    the run exits non-zero. That is an environment gap, not a harness failure, and
    the harness never reports a tree as installed when it is not.

    A repository without a lockfile is reported and skipped: an unpinned install
    would make any measurement taken from it irreproducible.

    Nothing here reads or rewrites corpus source. Files are installed in place,
    inside the git-ignored benchmark tree.

.PARAMETER Root
    The directory that contains `benchmarks/repos`. When omitted, the nearest
    `benchmarks/repos` above this script is used, so the script works from a
    worktree whose own tree has no benchmark checkout.

.PARAMETER Scope
    Dev (benchmarks/repos/typescript), Holdout
    (benchmarks/repos/holdout/typescript) or All. Default: All.

.PARAMETER Repo
    Repository directory names to restrict the run to, e.g. -Repo zod,vite.

.PARAMETER DryRun
    Print the resolved install plan (manager, pin bypass, workspace file, frozen
    semantics) without installing anything.

.PARAMETER Force
    Install even when `node_modules/.keller-ts-install.json` says the tree is
    already at the pinned versions.

.EXAMPLE
    pwsh -File scripts/install_ts_deps.ps1 -DryRun

.EXAMPLE
    pwsh -File scripts/install_ts_deps.ps1 -Scope Dev -Repo zod

.NOTES
    Requires Node.js. `pnpm`/`yarn`/`bun` must be on PATH for corpora that pin
    them; the script reports a missing package manager instead of substituting
    one, because the lockfile format is not interchangeable.
#>
[CmdletBinding()]
param(
    [string]$Root,
    [ValidateSet('Dev', 'Holdout', 'All')]
    [string]$Scope = 'All',
    [string[]]$Repo,
    [switch]$DryRun,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Find-BenchmarkRoot {
    param([string]$Start)

    $candidate = $Start
    for ($i = 0; $i -lt 4; $i++) {
        $probe = Join-Path $candidate 'benchmarks\repos'
        if (Test-Path -LiteralPath $probe -PathType Container) {
            return (Resolve-Path -LiteralPath $probe).Path
        }
        $parent = Split-Path -Path $candidate -Parent
        if ([string]::IsNullOrEmpty($parent) -or $parent -eq $candidate) {
            break
        }
        $candidate = $parent
    }
    return $null
}

function Find-SiblingBenchmarkRoot {
    param([string]$Start)

    # A git worktree lives beside the checkout that holds the (git-ignored)
    # benchmark corpus, so also look at the siblings of the script's ancestors.
    $ancestor = $Start
    for ($i = 0; $i -lt 3; $i++) {
        $parent = Split-Path -Path $ancestor -Parent
        if ([string]::IsNullOrEmpty($parent) -or $parent -eq $ancestor) {
            return $null
        }
        if (Test-Path -LiteralPath $parent -PathType Container) {
            foreach ($sibling in Get-ChildItem -LiteralPath $parent -Directory) {
                $probe = Join-Path $sibling.FullName 'benchmarks\repos'
                if (Test-Path -LiteralPath $probe -PathType Container) {
                    return (Resolve-Path -LiteralPath $probe).Path
                }
            }
        }
        $ancestor = $parent
    }
    return $null
}

function Get-CorpusDirectories {
    param([string]$ReposRoot, [string]$Scope)

    $dirs = New-Object System.Collections.Generic.List[string]
    $devRoot = Join-Path $ReposRoot 'typescript'
    if ($Scope -in @('Dev', 'All') -and (Test-Path -LiteralPath $devRoot -PathType Container)) {
        Get-ChildItem -LiteralPath $devRoot -Directory | ForEach-Object { $dirs.Add($_.FullName) }
    }
    $holdoutRoot = Join-Path (Join-Path $ReposRoot 'holdout') 'typescript'
    if ($Scope -in @('Holdout', 'All') -and (Test-Path -LiteralPath $holdoutRoot -PathType Container)) {
        Get-ChildItem -LiteralPath $holdoutRoot -Directory | ForEach-Object { $dirs.Add($_.FullName) }
    }
    return $dirs
}

function Get-InstallPlan {
    param([string]$Directory)

    if (-not (Test-Path -LiteralPath (Join-Path $Directory 'package.json') -PathType Leaf)) {
        return $null
    }
    if (Test-Path -LiteralPath (Join-Path $Directory 'pnpm-lock.yaml') -PathType Leaf) {
        return [pscustomobject]@{ Manager = 'pnpm'; Lockfile = 'pnpm-lock.yaml'; Command = 'pnpm'; Arguments = @('install', '--frozen-lockfile', '--ignore-scripts') }
    }
    if (Test-Path -LiteralPath (Join-Path $Directory 'package-lock.json') -PathType Leaf) {
        return [pscustomobject]@{ Manager = 'npm'; Lockfile = 'package-lock.json'; Command = 'npm'; Arguments = @('ci', '--ignore-scripts') }
    }
    if (Test-Path -LiteralPath (Join-Path $Directory 'npm-shrinkwrap.json') -PathType Leaf) {
        return [pscustomobject]@{ Manager = 'npm'; Lockfile = 'npm-shrinkwrap.json'; Command = 'npm'; Arguments = @('ci', '--ignore-scripts') }
    }
    if (Test-Path -LiteralPath (Join-Path $Directory 'yarn.lock') -PathType Leaf) {
        return [pscustomobject]@{ Manager = 'yarn'; Lockfile = 'yarn.lock'; Command = 'yarn'; Arguments = @('install', '--frozen-lockfile') }
    }
    # Re-wrapped as an array: a pipeline that matches nothing yields $null, and a single
    # match yields a bare string, neither of which has .Count under Set-StrictMode.
    $bunLock = @(@('bun.lock', 'bun.lockb') | Where-Object { Test-Path -LiteralPath (Join-Path $Directory $_) -PathType Leaf })
    if ($bunLock.Count -gt 0) {
        return [pscustomobject]@{ Manager = 'bun'; Lockfile = $bunLock[0]; Command = 'bun'; Arguments = @('install', '--frozen-lockfile') }
    }
    return [pscustomobject]@{ Manager = 'none'; Lockfile = ''; Command = ''; Arguments = @() }
}

# ─── manifest / pin / workspace handling (generic, no repository names) ──────

function Read-Utf8Text {
    param([string]$Path)

    return [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($Path))
}

function Write-Utf8Text {
    param([string]$Path, [string]$Text)

    $encoding = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Text, $encoding)
}

function Get-FileSha256 {
    param([string]$Path)

    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
}

function Get-JsonString {
    param($Json, [string]$Name)

    if ($null -eq $Json) {
        return ''
    }
    $property = $Json.PSObject.Properties[$Name]
    if ($null -eq $property) {
        return ''
    }
    return [string]$property.Value
}

function Get-ManifestInfo {
    param([string]$Directory)

    $path = Join-Path $Directory 'package.json'
    $text = Read-Utf8Text -Path $path
    $json = $null
    try {
        $json = $text | ConvertFrom-Json
    }
    catch {
        $json = $null
    }
    return [pscustomobject]@{
        Path   = $path
        Text   = $text
        Json   = $json
        Sha256 = (Get-FileSha256 -Path $path)
    }
}

function Get-PinnedPackageManager {
    param($Json)

    if ($null -eq $Json) {
        return $null
    }
    $property = $Json.PSObject.Properties['packageManager']
    if ($null -eq $property) {
        return $null
    }
    $value = [string]$property.Value
    if ([string]::IsNullOrWhiteSpace($value)) {
        return $null
    }
    $at = $value.LastIndexOf('@')
    if ($at -lt 1) {
        return [pscustomobject]@{ Name = $value; Version = '' }
    }
    return [pscustomobject]@{ Name = $value.Substring(0, $at); Version = $value.Substring($at + 1) }
}

function Get-ToolVersion {
    param([string]$Command)

    $previousPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $lines = @(& $Command '--version' 2>$null)
    }
    catch {
        $lines = @()
    }
    finally {
        $ErrorActionPreference = $previousPreference
    }
    if ($lines.Count -eq 0) {
        return ''
    }
    return ([string]$lines[0]).Trim()
}

function Get-ManagerOverride {
    param($Pinned, [string]$ManagerName, [string]$InstalledVersion)

    if ($null -eq $Pinned) {
        return $null
    }
    $pinnedName = $Pinned.Name.Trim()
    if ($pinnedName -ne $ManagerName) {
        $detail = ''
        if ($Pinned.Version) {
            $detail = "$pinnedName@$($Pinned.Version)"
        }
        else {
            $detail = $pinnedName
        }
        return [pscustomobject]@{
            Reason = "package.json pins '$detail', which is not the '$ManagerName' that owns this lockfile"
        }
    }
    if ($Pinned.Version -and $InstalledVersion -and $InstalledVersion -ne $Pinned.Version) {
        # pnpm (and corepack) refuse to run when the pinned version differs from the one installed.
        return [pscustomobject]@{
            Reason = "package.json pins '$pinnedName@$($Pinned.Version)' but $ManagerName $InstalledVersion is installed"
        }
    }
    return $null
}

function Remove-PackageManagerField {
    param([string]$Text, [string]$Path)

    $linePattern = '(?m)^[ \t]*"packageManager"[ \t]*:[ \t]*"(?:[^"\\]|\\.)*"[ \t]*,[ \t]*\r?\n'
    $stripped = [regex]::Replace($Text, $linePattern, '')
    if ($stripped -eq $Text) {
        $inlinePattern = '"packageManager"[ \t]*:[ \t]*"(?:[^"\\]|\\.)*"[ \t]*,[ \t]*'
        $stripped = [regex]::Replace($Text, $inlinePattern, '')
    }
    if ($stripped -eq $Text) {
        throw "could not remove the packageManager field from $Path"
    }
    # Removing the last property can leave a dangling comma before the closing brace.
    $stripped = [regex]::Replace($stripped, ',([ \t\r\n]*})', '$1')
    try {
        $null = $stripped | ConvertFrom-Json
    }
    catch {
        throw "removing the packageManager field produced invalid JSON in ${Path}: $($_.Exception.Message)"
    }
    return $stripped
}

function Get-WorkspacePatterns {
    param($Json)

    $patterns = New-Object System.Collections.Generic.List[string]
    if ($null -eq $Json) {
        return @()
    }
    $property = $Json.PSObject.Properties['workspaces']
    if ($null -eq $property) {
        return @()
    }
    $value = $property.Value
    if ($value -is [System.Array]) {
        foreach ($item in $value) {
            if ($item -is [string] -and $item.Trim()) {
                $patterns.Add([string]$item)
            }
        }
        return $patterns.ToArray()
    }
    $packages = $value.PSObject.Properties['packages']
    if ($null -ne $packages -and $packages.Value -is [System.Array]) {
        foreach ($item in $packages.Value) {
            if ($item -is [string] -and $item.Trim()) {
                $patterns.Add([string]$item)
            }
        }
    }
    return $patterns.ToArray()
}

function New-WorkspaceFileText {
    param([string[]]$Patterns)

    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('packages:')
    foreach ($pattern in $Patterns) {
        $quoted = $pattern.Replace("'", "''")
        $lines.Add("  - '$quoted'")
    }
    return (($lines -join "`n") + "`n")
}

# ─── install stamp (idempotency) ─────────────────────────────────────────────

function Get-InstallStampPath {
    param([string]$Directory)

    return (Join-Path (Join-Path $Directory 'node_modules') '.keller-ts-install.json')
}

function Test-InstallUpToDate {
    param([string]$Directory, [string]$ManagerName, [string]$LockfilePath, [string]$ManifestPath)

    $stampPath = Get-InstallStampPath -Directory $Directory
    if (-not (Test-Path -LiteralPath $stampPath -PathType Leaf)) {
        return $false
    }
    $stamp = $null
    try {
        $stamp = (Read-Utf8Text -Path $stampPath) | ConvertFrom-Json
    }
    catch {
        return $false
    }
    if ($null -eq $stamp) {
        return $false
    }
    if ((Get-JsonString -Json $stamp -Name 'manager') -ne $ManagerName) {
        return $false
    }
    if ((Get-JsonString -Json $stamp -Name 'lockfileSha256') -ne (Get-FileSha256 -Path $LockfilePath)) {
        return $false
    }
    if ((Get-JsonString -Json $stamp -Name 'packageJsonSha256') -ne (Get-FileSha256 -Path $ManifestPath)) {
        return $false
    }
    return $true
}

function Write-InstallStamp {
    param(
        [string]$Directory,
        [string]$ManagerName,
        [string]$LockfileName,
        [string]$LockfilePath,
        [string]$ManifestPath,
        [string]$CommandLine,
        [string]$FrozenSemantics
    )

    $stampPath = Get-InstallStampPath -Directory $Directory
    $payload = [ordered]@{
        tool             = 'scripts/install_ts_deps.ps1'
        manager          = $ManagerName
        lockfile         = $LockfileName
        lockfileSha256   = (Get-FileSha256 -Path $LockfilePath)
        packageJsonSha256 = (Get-FileSha256 -Path $ManifestPath)
        command          = $CommandLine
        frozen           = $FrozenSemantics
        installedAtUtc   = [DateTime]::UtcNow.ToString('o')
    }
    Write-Utf8Text -Path $stampPath -Text ($payload | ConvertTo-Json -Depth 4)
}

# ─── process execution ──────────────────────────────────────────────────────

function Invoke-InstallAttempt {
    param([string]$Directory, [string]$Command, [string[]]$Arguments)

    # Package managers write progress and warnings to stderr; with
    # $ErrorActionPreference = 'Stop' PowerShell would abort on the first such line,
    # so the child's output is captured with the preference relaxed and the exit code
    # is the only success signal.
    $previousPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $output = @()
    $exitCode = 0
    try {
        Push-Location -LiteralPath $Directory
        try {
            $output = & $Command @Arguments 2>&1
            $exitCode = 0
            if (Test-Path variable:global:LASTEXITCODE) {
                if ($null -ne $global:LASTEXITCODE) {
                    $exitCode = [int]$global:LASTEXITCODE
                }
            }
        }
        finally {
            Pop-Location
        }
    }
    finally {
        $ErrorActionPreference = $previousPreference
    }
    return [pscustomobject]@{ Output = $output; ExitCode = $exitCode }
}

function Get-UnexpectedTrackedChanges {
    param([string]$Directory)

    if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
        return @()
    }
    if (-not (Test-Path -LiteralPath (Join-Path $Directory '.git'))) {
        return @()
    }
    $previousPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        Push-Location -LiteralPath $Directory
        try {
            $lines = @(& git status --porcelain 2>$null)
        }
        finally {
            Pop-Location
        }
    }
    finally {
        $ErrorActionPreference = $previousPreference
    }
    $relevant = New-Object System.Collections.Generic.List[string]
    foreach ($line in $lines) {
        $text = [string]$line
        if ([string]::IsNullOrWhiteSpace($text)) {
            continue
        }
        $path = $text
        if ($text.Length -gt 3) {
            $path = $text.Substring(3).Trim()
        }
        if ($path -like '*node_modules*') {
            continue
        }
        $relevant.Add($text)
    }
    return $relevant.ToArray()
}

if (-not $Root) {
    $Root = Find-BenchmarkRoot -Start $PSScriptRoot
}
if (-not $Root) {
    $Root = Find-SiblingBenchmarkRoot -Start $PSScriptRoot
}
if (-not $Root) {
    $Root = Find-BenchmarkRoot -Start (Get-Location).Path
}
if (-not $Root) {
    Write-Error "Could not find benchmarks\repos. Pass -Root <path to benchmarks\repos>."
}
if (Test-Path -LiteralPath (Join-Path $Root 'repos') -PathType Container) {
    $Root = Join-Path $Root 'repos'
}
if (-not (Test-Path -LiteralPath $Root -PathType Container)) {
    Write-Error "Benchmark root '$Root' does not exist."
}

Write-Host "TypeScript dependency install harness"
Write-Host "  corpus root: $Root"
Write-Host "  scope:       $Scope"
if ($DryRun) {
    Write-Host "  mode:        DRY RUN (nothing is installed)"
}
if ($Force) {
    Write-Host "  force:       stamps are ignored"
}
Write-Host ''

# Under Set-StrictMode a pipeline that yields a single item loses .Count, so every
# filtered result is re-wrapped as an array.
$directories = @(Get-CorpusDirectories -ReposRoot $Root -Scope $Scope)
if ($Repo) {
    $directories = @($directories | Where-Object { $Repo -contains (Split-Path -Leaf $_) })
}
if ($directories.Count -eq 0) {
    Write-Host "No repositories matched. Nothing to do."
    exit 0
}

$installed = New-Object System.Collections.Generic.List[string]
$skipped = New-Object System.Collections.Generic.List[string]
$failed = New-Object System.Collections.Generic.List[string]
$blocked = New-Object System.Collections.Generic.List[string]

foreach ($directory in $directories) {
    $name = Split-Path -Leaf $directory
    $plan = Get-InstallPlan -Directory $directory
    if ($null -eq $plan) {
        Write-Host ("[{0}] no package.json - skipped" -f $name)
        $skipped.Add("$name (no package.json)")
        continue
    }
    if ($plan.Manager -eq 'none') {
        Write-Host ("[{0}] no lockfile - skipped (an unpinned install is not reproducible)" -f $name)
        $skipped.Add("$name (no lockfile)")
        continue
    }
    $executable = Get-Command $plan.Command -ErrorAction SilentlyContinue
    if (-not $executable) {
        Write-Host ("[{0}] {1} is not on PATH - skipped" -f $name, $plan.Command)
        $skipped.Add("$name ($($plan.Command) missing)")
        continue
    }

    $manifest = $null
    try {
        $manifest = Get-ManifestInfo -Directory $directory
    }
    catch {
        $manifest = $null
    }
    $manifestPath = Join-Path $directory 'package.json'
    $lockfilePath = Join-Path $directory $plan.Lockfile

    if (-not $Force -and (Test-InstallUpToDate -Directory $directory -ManagerName $plan.Manager -LockfilePath $lockfilePath -ManifestPath $manifestPath)) {
        Write-Host ("[{0}] already installed at the pinned versions (stamp matches {1}) - skipped" -f $name, $plan.Lockfile)
        $skipped.Add("$name (up to date)")
        continue
    }

    $toolVersion = Get-ToolVersion -Command $plan.Command
    $pinned = $null
    $override = $null
    if ($null -ne $manifest) {
        $pinned = Get-PinnedPackageManager -Json $manifest.Json
        $override = Get-ManagerOverride -Pinned $pinned -ManagerName $plan.Manager -InstalledVersion $toolVersion
    }

    $workspacePatterns = @()
    $createWorkspaceFile = $false
    $workspacePath = Join-Path $directory 'pnpm-workspace.yaml'
    if ($plan.Manager -eq 'pnpm' -and $null -ne $manifest) {
        $workspacePatterns = @(Get-WorkspacePatterns -Json $manifest.Json)
        if ($workspacePatterns.Count -gt 0 -and -not (Test-Path -LiteralPath $workspacePath) -and -not (Test-Path -LiteralPath (Join-Path $directory 'pnpm-workspace.yml'))) {
            $createWorkspaceFile = $true
        }
    }

    Write-Host ("[{0}] {1} {2} ({3})" -f $name, $plan.Command, ($plan.Arguments -join ' '), $plan.Lockfile)
    if ($toolVersion) {
        Write-Host ("    manager: {0} {1}" -f $plan.Manager, $toolVersion)
    }
    if ($null -ne $override) {
        Write-Host ("    package-manager pin: {0}" -f $override.Reason)
        Write-Host ("    pin bypass: the field is removed from package.json for this install and the original bytes are restored afterwards")
    }
    if ($createWorkspaceFile) {
        Write-Host ("    workspace file: creating a temporary pnpm-workspace.yaml from package.json workspaces ({0})" -f ($workspacePatterns -join ', '))
    }
    Write-Host ("    frozen semantics: {0}" -f $(if ($plan.Manager -eq 'npm') { 'npm ci (rebuilds node_modules from the lockfile)' } else { '--frozen-lockfile' }))

    if ($DryRun) {
        $installed.Add("$name (dry run)")
        continue
    }

    $manifestBytes = $null
    if (Test-Path -LiteralPath $manifestPath -PathType Leaf) {
        $manifestBytes = [System.IO.File]::ReadAllBytes($manifestPath)
    }
    $lockfileBytes = [System.IO.File]::ReadAllBytes($lockfilePath)
    $manifestShaBefore = $null
    if ($null -ne $manifestBytes) {
        $manifestShaBefore = Get-FileSha256 -Path $manifestPath
    }
    $lockfileShaBefore = Get-FileSha256 -Path $lockfilePath

    $createdWorkspace = $false
    $success = $false
    $frozenSemantics = 'frozen'
    $commandLine = ''
    $failureDetail = ''
    $environmentBlocked = ''

    try {
        if ($null -ne $override -and $null -ne $manifest) {
            Write-Utf8Text -Path $manifestPath -Text (Remove-PackageManagerField -Text $manifest.Text -Path $manifestPath)
        }
        if ($createWorkspaceFile) {
            Write-Utf8Text -Path $workspacePath -Text (New-WorkspaceFileText -Patterns $workspacePatterns)
            $createdWorkspace = $true
        }

        $result = Invoke-InstallAttempt -Directory $directory -Command $plan.Command -Arguments ([string[]]@($plan.Arguments))
        foreach ($line in $result.Output) {
            Write-Host ("    {0}" -f $line)
        }
        if ($result.ExitCode -eq 0) {
            $success = $true
            $frozenSemantics = 'frozen'
            $commandLine = ($plan.Command + ' ' + ($plan.Arguments -join ' '))
        }
        elseif ($plan.Manager -eq 'npm') {
            # `npm ci` fails on snapshots whose lockfile carries conflicting peer ranges;
            # the same lockfile resolves with npm's documented legacy peer resolution.
            Write-Host ("    retry: npm ci failed with exit code {0}; retrying with --legacy-peer-deps because the snapshot lockfile carries conflicting peer ranges" -f $result.ExitCode)
            $legacyArguments = [string[]](@($plan.Arguments) + '--legacy-peer-deps')
            $retry = Invoke-InstallAttempt -Directory $directory -Command $plan.Command -Arguments $legacyArguments
            foreach ($line in $retry.Output) {
                Write-Host ("    {0}" -f $line)
            }
            if ($retry.ExitCode -eq 0) {
                $success = $true
                $frozenSemantics = 'frozen (npm ci semantics, legacy peer resolution)'
                $commandLine = ($plan.Command + ' ' + ($legacyArguments -join ' '))
            }
            else {
                $failureDetail = "npm ci failed with exit code $($retry.ExitCode)"
            }
        }
        elseif ($plan.Manager -eq 'pnpm') {
            # Generic relaxations, tried in the order their errors appear. Every one of them is
            # reported with its reason; the tracked lockfile is restored byte-identically anyway.
            $pnpmArguments = New-Object System.Collections.Generic.List[string]
            $pnpmArguments.Add('install')
            $pnpmArguments.Add('--frozen-lockfile')
            $pnpmArguments.Add('--ignore-scripts')
            $relaxations = New-Object System.Collections.Generic.List[string]
            for ($round = 0; $round -lt 5; $round++) {
                $current = [string[]]$pnpmArguments.ToArray()
                if ($round -eq 0) {
                    $attempt = $result
                }
                else {
                    $attempt = Invoke-InstallAttempt -Directory $directory -Command $plan.Command -Arguments $current
                    foreach ($line in $attempt.Output) {
                        Write-Host ("    {0}" -f $line)
                    }
                }
                if ($attempt.ExitCode -eq 0) {
                    $success = $true
                    if ($relaxations.Count -eq 0) {
                        $frozenSemantics = 'frozen'
                    }
                    else {
                        $frozenSemantics = ($relaxations -join '; ')
                    }
                    $commandLine = ($plan.Command + ' ' + ($current -join ' '))
                    break
                }
                $attemptText = ($attempt.Output | Out-String)
                if ($attemptText -match 'ERR_PNPM_[A-Z_]*LOCKFILE[A-Z_]*' -and $pnpmArguments.Contains('--frozen-lockfile')) {
                    Write-Host ("    retry: --frozen-lockfile was rejected because the tracked lockfile's workspace importers were written by a different resolver (see the ERR_PNPM_LOCKFILE_* line above).")
                    Write-Host ("    retry: installing without frozen; the tracked lockfile is restored byte-identically afterwards, so the install state never depends on a rewritten lockfile.")
                    $frozenIndex = $pnpmArguments.IndexOf('--frozen-lockfile')
                    $pnpmArguments[$frozenIndex] = '--no-frozen-lockfile'
                    $relaxations.Add('no-frozen (foreign-resolver lockfile)')
                    continue
                }
                if ($attemptText -match 'ERR_PNPM_UNEXPECTED_PKG_CONTENT_IN_STORE' -and -not $pnpmArguments.Contains('--config.strict-store-pkg-content-check=false')) {
                    Write-Host ("    retry: pnpm's shared store holds an aliased package under its real package name, which the store content check rejects (see ERR_PNPM_UNEXPECTED_PKG_CONTENT_IN_STORE above).")
                    Write-Host ("    retry: disabling only that store content check for this install; the versions still come from the tracked lockfile, which is restored byte-identically afterwards.")
                    $pnpmArguments.Add('--config.strict-store-pkg-content-check=false')
                    $relaxations.Add('shared-store alias content check disabled')
                    continue
                }
                if ($attemptText -match 'ERR_PNPM_UNSUPPORTED_ENGINE') {
                    $environmentBlocked = "the corpus pins a Node/pnpm engine this host does not provide (see the ERR_PNPM_UNSUPPORTED_ENGINE details above); install the pinned toolchain to install this corpus"
                }
                $failureDetail = "pnpm install failed with exit code $($attempt.ExitCode)"
                break
            }
        }
        else {
            $failureDetail = "$($plan.Command) failed with exit code $($result.ExitCode)"
        }
    }
    finally {
        if ($null -ne $manifestBytes) {
            [System.IO.File]::WriteAllBytes($manifestPath, $manifestBytes)
        }
        [System.IO.File]::WriteAllBytes($lockfilePath, $lockfileBytes)
        if ($createdWorkspace -and (Test-Path -LiteralPath $workspacePath)) {
            Remove-Item -LiteralPath $workspacePath -Force
        }
    }

    if ($null -ne $manifestShaBefore -and (Get-FileSha256 -Path $manifestPath) -ne $manifestShaBefore) {
        Write-Host ("[{0}] FAILED: package.json was not restored byte-identically" -f $name)
        $failed.Add("$name (package.json not restored)")
        continue
    }
    if ((Get-FileSha256 -Path $lockfilePath) -ne $lockfileShaBefore) {
        Write-Host ("[{0}] FAILED: {1} was not restored byte-identically" -f $name, $plan.Lockfile)
        $failed.Add("$name ($($plan.Lockfile) not restored)")
        continue
    }

    if (-not $success -and $environmentBlocked) {
        Write-Host ("[{0}] BLOCKED: {1}" -f $name, $environmentBlocked)
        $blocked.Add($name)
        continue
    }

    if (-not $success) {
        Write-Host ("[{0}] FAILED: {1}" -f $name, $failureDetail)
        $failed.Add($name)
        continue
    }

    Write-InstallStamp -Directory $directory -ManagerName $plan.Manager -LockfileName $plan.Lockfile -LockfilePath $lockfilePath -ManifestPath $manifestPath -CommandLine $commandLine -FrozenSemantics $frozenSemantics
    Write-Host ("[{0}] installed ({1})" -f $name, $commandLine)

    $unexpected = @(Get-UnexpectedTrackedChanges -Directory $directory)
    if ($unexpected.Count -gt 0) {
        Write-Host ("    warning: the working tree of this corpus was already modified before the install (not by this script):")
        foreach ($line in $unexpected) {
            Write-Host ("      {0}" -f $line)
        }
    }
    $installed.Add($name)
}

Write-Host ''
Write-Host ("installed: {0}   skipped: {1}   failed: {2}   blocked: {3}" -f $installed.Count, $skipped.Count, $failed.Count, $blocked.Count)
foreach ($entry in $skipped) {
    Write-Host ("  skipped: {0}" -f $entry)
}
foreach ($entry in $failed) {
    Write-Host ("  failed:  {0}" -f $entry)
}
foreach ($entry in $blocked) {
    Write-Host ("  blocked: {0} (host toolchain, not a harness failure)" -f $entry)
}
if ($failed.Count -gt 0 -or $blocked.Count -gt 0) {
    exit 1
}
if (-not $DryRun) {
    Write-Host ''
    Write-Host 'Next: audit a corpus and confirm the notes report the indexed declaration files,'
    Write-Host 'e.g. "module resolution: indexed N dependency typing source(s)", which means'
    Write-Host 'framework types are in use rather than only the corpus source.'
}
exit 0

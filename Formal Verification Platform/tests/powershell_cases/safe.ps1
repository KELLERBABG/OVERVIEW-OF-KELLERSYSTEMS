function Invoke-SafeExec([string]$Arg) {
    Write-Output $Arg
}

function Test-SafeNull($Obj) {
    if ($null -ne $Obj) {
        return $Obj.Length
    }
}

function Invoke-SafeError([string]$Path) {
    try {
        Get-Content $Path -ErrorAction Stop
    } catch {
        return $null
    }
}

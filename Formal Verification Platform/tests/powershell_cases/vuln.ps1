function Invoke-VulnInjection([string]$Cmd) {
    Invoke-Expression $Cmd
}

function Test-VulnNull() {
    $obj = $null
    return $obj.Length
}

function Invoke-VulnError([string]$Path) {
    Get-Content $Path
}

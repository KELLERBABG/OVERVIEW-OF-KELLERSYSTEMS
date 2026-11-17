import io, sys

P = 'src/powershell/mod.rs'
with io.open(P, encoding='utf-8', newline='') as f:
    b = f.read()
crlf = '\r\n' in b
s = b.replace('\r\n', '\n')


def sub(old, new, count=1):
    global s
    if s.count(old) != count:
        print('FAIL count=%d for %r' % (s.count(old), old[:90]))
        sys.exit(1)
    s = s.replace(old, new)


# Any explicit `-ErrorAction` is a decision about errors (Stop, SilentlyContinue, Ignore,
# Inquire, an expression); the alias `-EA` spells the same parameter.
OLD = '''/// `-ErrorAction Stop` in every spelling PowerShell accepts, including the `-EA` alias
/// and the `-ErrorAction:Stop` / `-ErrorAction=Stop` forms.
fn error_action_stops(lower: &str) -> bool {
    for pat in ["-erroraction", "-ea"] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(pat) {
            let start = from + pos + pat.len();
            let rest = lower[start..].trim_start_matches([':', '=', ' ', '\\t']);
            if rest.starts_with("stop") {
                return true;
            }
            from = start;
        }
    }
    false
}'''
NEW = '''/// An explicit `-ErrorAction` parameter in any spelling PowerShell accepts: the long
/// name (`-ErrorAction Stop`, `-ErrorAction:Stop`, `-ErrorAction=Stop`) and the `-EA`
/// alias. The value decides *how* errors are handled — `Stop` raises, `SilentlyContinue`
/// and `Ignore` suppress — but in all of them the author made a decision, so the cmdlet
/// is not unchecked. `-eachtest…`-style switch names must not count as the alias.
fn error_action_parameter(lower: &str) -> bool {
    if lower.contains("-erroraction") {
        return true;
    }
    let mut from = 0;
    while let Some(pos) = lower[from..].find("-ea") {
        let start = from + pos + 3;
        match lower[start..].chars().next() {
            None => return true,
            Some(c) if c.is_whitespace() || c == ':' || c == '=' => return true,
            _ => from = start,
        }
    }
    false
}'''
sub(OLD, NEW)
sub('|| error_action_stops(&lower)', '|| error_action_parameter(&lower)')

# ---------------------------------------------------------------------------
# Tests: each fixed cause gets a test, and a counter-probe that the real defect
# is still reported.
# ---------------------------------------------------------------------------
TESTS = '''
    #[test]
    fn test_ps_documentation_is_not_a_cmdlet_call() {
        let audit = analyze(
            "function f($p) {\\n    <#\\n    .SYNOPSIS\\n        Mock Set-Content {}\\n        Remove-Item $p\\n    #>\\n    $text = @\\"\\n    Set-Content -Path $p\\n\\"@\\n    Remove-Item $p\\n}\\n",
        );
        let msgs: Vec<&str> = audit.findings.iter().map(|f| f.message.as_str()).collect();
        assert_eq!(msgs.len(), 1, "only the real call is a finding: {msgs:?}");
        assert!(msgs[0].contains("Remove-Item $p"), "{msgs:?}");
    }

    #[test]
    fn test_ps_cmdlet_in_argument_position_is_not_a_call() {
        let audit = analyze(
            "function f($p) {\\n    Mock Set-Content {}\\n    Should -Invoke Set-Content -Exactly 1\\n    Write-Host 'Get-Content is fine here'\\n    Remove-Item $p\\n}\\n",
        );
        let msgs: Vec<&str> = audit.findings.iter().map(|f| f.message.as_str()).collect();
        assert_eq!(msgs.len(), 1, "only the real call is a finding: {msgs:?}");
        assert!(msgs[0].contains("Remove-Item $p"), "{msgs:?}");
    }

    #[test]
    fn test_ps_created_path_is_proved_for_later_reads() {
        // The copy is guarded, so if execution continues the destination exists and the
        // read cannot fail on a missing path.
        let guarded = analyze(
            "function f($src, $dst) {\\n    Copy-Item -Path $src -Destination $dst -ErrorAction Stop\\n    $c = Get-Content $dst\\n}\\n",
        );
        assert!(
            guarded.findings.is_empty(),
            "a guarded copy creates its destination: {:?}",
            guarded.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        // Counter-probe: without the guard nothing is known about the destination, and
        // both the copy and the read stay findings.
        let unguarded = analyze(
            "function f($src, $dst) {\\n    Copy-Item -Path $src -Destination $dst\\n    $c = Get-Content $dst\\n}\\n",
        );
        assert_eq!(unguarded.findings.len(), 2, "{:?}", unguarded.findings.len());
        // Counter-probe: removing the path forgets the fact again.
        let removed = analyze(
            "function f($src, $dst) {\\n    Copy-Item -Path $src -Destination $dst -ErrorAction Stop\\n    Remove-Item $dst -ErrorAction Stop\\n    $c = Get-Content $dst\\n}\\n",
        );
        assert_eq!(removed.findings.len(), 1, "{:?}", removed.findings.len());
        assert!(removed.findings[0].message.contains("Get-Content"), "{:?}", removed.findings[0].message);
    }

    #[test]
    fn test_ps_not_is_the_same_negation_as_bang() {
        let guarded = analyze(
            "function f($p) {\\n    if (-not (Test-Path $p)) {\\n        return\\n    }\\n    Remove-Item $p\\n}\\n",
        );
        assert!(
            guarded.findings.is_empty(),
            "`-not (Test-Path)` guards like `!(Test-Path)`: {:?}",
            guarded.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        // Counter-probe: the same negation without a terminating branch proves nothing.
        let open = analyze(
            "function f($p) {\\n    if (-not (Test-Path $p)) {\\n        Write-Host 'missing'\\n    }\\n    Remove-Item $p\\n}\\n",
        );
        assert_eq!(open.findings.len(), 1, "{:?}", open.findings.len());
    }

    #[test]
    fn test_ps_error_action_alias_counts_as_handling() {
        let audit = analyze(
            "function f($p) {\\n    Remove-Item $p -EA Stop\\n    Remove-Item $p -ErrorAction SilentlyContinue\\n    Set-Content -Path $p -Value 'x' -ea:stop\\n}\\n",
        );
        assert!(
            audit.findings.is_empty(),
            "every -EA / -ErrorAction spelling is handling: {:?}",
            audit.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        // Counter-probe: without any of them the call is still a finding.
        let bare = analyze("function f($p) {\\n    Remove-Item $p\\n}\\n");
        assert_eq!(bare.findings.len(), 1, "{:?}", bare.findings.len());
    }
'''

idx = s.rstrip().rfind('}')
s = s[:idx] + TESTS + '}\n'

if crlf:
    s = s.replace('\n', '\r\n')
with io.open(P, 'w', encoding='utf-8', newline='') as f:
    f.write(s)
print('ps tests + erroraction patched')

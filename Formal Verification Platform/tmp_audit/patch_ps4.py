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


# --- env field --------------------------------------------------------------
sub(
    """    /// Variables proven to name an existing filesystem path: a `Test-Path` guard that
    /// returned true, or the falling-through side of a "missing, so give up" check.
    pub existing: HashSet<String>,""",
    """    /// Variables proven to name an existing filesystem path: a `Test-Path` guard that
    /// returned true, the falling-through side of a "missing, so give up" check, or a
    /// loop variable over items that `Get-ChildItem` produced.
    pub existing: HashSet<String>,
    /// Variables holding a `Get-ChildItem` result: every item in such a collection is an
    /// existing path, so a `foreach` over it binds an existing path.
    pub path_collections: HashSet<String>,""",
)

# --- flow: Get-ChildItem assignment and foreach over such a collection ------
sub(
    """    fn update_path_facts(&self, stmt: &str, in_try: bool, env: &mut PsEnv) {
        let tokens = command_position_tokens(stmt);""",
    """    fn update_path_facts(&self, stmt: &str, in_try: bool, env: &mut PsEnv) {
        // `$files = Get-ChildItem …` is a collection of things that exist, so a
        // `foreach ($file in $files) { Remove-Item $file.FullName }` removes paths whose
        // presence is not in doubt. Re-assigning the collection forgets the fact.
        if let Some((lhs, rhs)) = split_assignment(stmt) {
            let name = lhs
                .trim()
                .strip_prefix('$')
                .map(|n| n.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("").to_lowercase())
                .unwrap_or_default();
            if !name.is_empty() {
                env.path_collections.remove(&name);
                env.existing.remove(&name);
                let rhs_tokens = command_position_tokens(rhs);
                if rhs_tokens.first().map(String::as_str) == Some("get-childitem") {
                    env.path_collections.insert(name);
                }
            }
        }
        if let Some((item, collection)) = foreach_header(stmt) {
            if env.path_collections.contains(&collection) {
                env.existing.insert(item);
            }
        }
        let tokens = command_position_tokens(stmt);""",
)

# --- helpers ----------------------------------------------------------------
HELPERS = '''
/// Split `$lhs = rhs` at the first assignment outside quotes.
fn split_assignment(stmt: &str) -> Option<(&str, &str)> {
    let mut quote: Option<char> = None;
    let bytes = stmt.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\\'' {
            quote = Some(c);
            i += 1;
            continue;
        }
        if c == '=' {
            let prev = if i > 0 { bytes[i - 1] as char } else { ' ' };
            let next = if i + 1 < bytes.len() { bytes[i + 1] as char } else { ' ' };
            if prev != '-' && prev != '+' && prev != '!' && prev != '=' && next != '=' {
                return Some((&stmt[..i], &stmt[i + 1..]));
            }
        }
        i += 1;
    }
    None
}

/// `foreach ($item in $collection)` → (`item`, `collection`), both lower-cased.
fn foreach_header(stmt: &str) -> Option<(String, String)> {
    let lower = stmt.to_lowercase();
    let rest = lower.trim_start();
    let rest = rest.strip_prefix("foreach")?.trim_start();
    let rest = rest.strip_prefix('(')?.trim();
    let item = rest.strip_prefix('$')?;
    let item: String = item
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    let after = rest[1 + item.len()..].trim_start();
    let after = after.strip_prefix("in")?.trim();
    let collection = after.strip_prefix('$')?;
    let collection: String = collection
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if item.is_empty() || collection.is_empty() {
        return None;
    }
    Some((item, collection))
}
'''

sub(
    "/// The critical cmdlets this frontend holds to the \"must handle its errors\" contract.",
    HELPERS.strip('\n') + "\n\n/// The critical cmdlets this frontend holds to the \"must handle its errors\" contract.",
)

# --- tests ------------------------------------------------------------------
TESTS = '''
    #[test]
    fn test_ps_childitem_loop_binds_existing_paths() {
        // Everything `Get-ChildItem` yields exists, so the loop variable names an
        // existing path and removing it cannot fail on a missing file.
        let guarded = analyze(
            "function Clean($dir) {\\n    $files = Get-ChildItem -Path $dir -Filter '*.log'\\n    foreach ($file in $files) {\\n        Remove-Item -Path $file.FullName -Force\\n    }\\n}\\n",
        );
        assert!(
            guarded.findings.is_empty(),
            "a Get-ChildItem loop binds existing paths: {:?}",
            guarded.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        // Counter-probe: a loop over anything else proves nothing.
        let unknown = analyze(
            "function Clean($names) {\\n    foreach ($file in $names) {\\n        Remove-Item -Path $file.FullName -Force\\n    }\\n}\\n",
        );
        assert_eq!(unknown.findings.len(), 1, "{:?}", unknown.findings.len());
        // Counter-probe: re-assigning the collection forgets where it came from.
        let reassigned = analyze(
            "function Clean($dir, $other) {\\n    $files = Get-ChildItem -Path $dir\\n    $files = $other\\n    foreach ($file in $files) {\\n        Remove-Item -Path $file.FullName -Force\\n    }\\n}\\n",
        );
        assert_eq!(reassigned.findings.len(), 1, "{:?}", reassigned.findings.len());
    }
'''

idx = s.rstrip().rfind('}')
s = s[:idx] + TESTS + '}\n'

if crlf:
    s = s.replace('\n', '\r\n')
with io.open(P, 'w', encoding='utf-8', newline='') as f:
    f.write(s)
print('childitem flow patched')

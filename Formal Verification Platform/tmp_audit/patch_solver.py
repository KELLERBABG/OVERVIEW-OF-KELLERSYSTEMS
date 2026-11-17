import io, sys

def patch(p, pairs):
    with io.open(p, encoding='utf-8', newline='') as f:
        b = f.read()
    crlf = '\r\n' in b
    s = b.replace('\r\n', '\n')
    for old, new in pairs:
        if s.count(old) != 1:
            print('FAIL %s count=%d %r' % (p, s.count(old), old[:70])); sys.exit(1)
        s = s.replace(old, new)
    if crlf:
        s = s.replace('\n', '\r\n')
    with io.open(p, 'w', encoding='utf-8', newline='') as f:
        f.write(s)

HELPERS = '''/// Name of the solver executable on this platform.
fn z3_exe_name() -> &'static str {
    if cfg!(windows) {
        "z3.exe"
    } else {
        "z3"
    }
}

/// Directories that may hold a project-local `.z3/` install, most specific
/// first: the crate root recorded at compile time (so a test or tool binary
/// started in any working directory still finds the checkout's own solver),
/// the working directory and its ancestors, then the ancestors of the running
/// executable.
fn solver_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf, roots: &mut Vec<PathBuf>| {
        if !roots.contains(&p) {
            roots.push(p);
        }
    };
    push(PathBuf::from(env!("CARGO_MANIFEST_DIR")), &mut roots);
    if let Ok(cwd) = std::env::current_dir() {
        for p in cwd.ancestors() {
            push(p.to_path_buf(), &mut roots);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for p in dir.ancestors() {
                push(p.to_path_buf(), &mut roots);
            }
        }
    }
    roots
}

/// A Z3 executable inside `root`'s project-local install: `.z3/current/bin/`
/// first, else the newest `.z3/<version>/bin/`.
fn local_z3_in_root(root: &Path) -> Option<PathBuf> {
    let z3 = root.join(".z3");
    let current = z3.join("current").join("bin").join(z3_exe_name());
    if current.is_file() {
        return Some(current);
    }
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&z3)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir() && path.file_name().map_or(false, |name| name != "current")
        })
        .collect();
    versions.sort();
    versions.reverse();
    versions
        .into_iter()
        .map(|dir| dir.join("bin").join(z3_exe_name()))
        .find(|candidate| candidate.is_file())
}

/// The checkout's own solver, found without any environment variable.
fn local_z3() -> Option<PathBuf> {
    solver_roots().into_iter().find_map(|root| local_z3_in_root(&root))
}

/// Discover available SMT solvers installed on the host system or project-local directories.
'''

OLD_START = '/// Discover available SMT solvers installed on the host system or project-local directories.\n'

Z3_BLOCK_OLD = '''    // 1. Z3 solver discovery
    if let Ok(path) = std::env::var("Z3_PATH") {
        let p = PathBuf::from(path);
        if p.exists() {
            candidates.push(SolverCandidate {
                kind: SolverBackendKind::Z3,
                path: p,
            });
        }
    } else {
        let local_z3 = PathBuf::from(".z3/current/bin/z3.exe");
        if local_z3.exists() {
            candidates.push(SolverCandidate {
                kind: SolverBackendKind::Z3,
                path: local_z3,
            });
        } else if let Ok(which_z3) = which("z3") {
            candidates.push(SolverCandidate {
                kind: SolverBackendKind::Z3,
                path: which_z3,
            });
        }
    }
'''

Z3_BLOCK_NEW = '''    // 1. Z3 solver discovery. An explicit override wins; otherwise the
    // checkout's own `.z3/` install is searched from the roots that can hold
    // it (manifest dir, working directory, executable), and PATH is the last
    // resort. No environment variable is required for a bundled install.
    let mut z3_path: Option<PathBuf> = None;
    for var in ["Z3_PATH", "KELLER_Z3"] {
        if let Ok(value) = std::env::var(var) {
            let candidate = PathBuf::from(value);
            if candidate.is_file() {
                z3_path = Some(candidate);
                break;
            }
        }
    }
    if z3_path.is_none() {
        if let Ok(home) = std::env::var("Z3_HOME") {
            let candidate = PathBuf::from(home).join("bin").join(z3_exe_name());
            if candidate.is_file() {
                z3_path = Some(candidate);
            }
        }
    }
    if z3_path.is_none() {
        z3_path = local_z3();
    }
    if z3_path.is_none() {
        z3_path = which("z3").ok();
    }
    // A file that exists but does not start (a truncated bundle, a mangled
    // checkout, a wrong architecture) must not be handed to the portfolio: it
    // would turn every query into an inconclusive warning and silently weaken
    // the verdicts. Probe it and fall back to PATH if it is not runnable.
    if let Some(path) = z3_path {
        let runs = Command::new(&path)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        let chosen = if runs {
            Some(path)
        } else {
            which("z3").ok().filter(|fallback| fallback != &path)
        };
        if let Some(path) = chosen {
            candidates.push(SolverCandidate {
                kind: SolverBackendKind::Z3,
                path,
            });
        }
    }
'''

patch('src/vir/portfolio.rs', [
    (OLD_START, HELPERS),
    (Z3_BLOCK_OLD, Z3_BLOCK_NEW),
])

TESTS = r'''
    #[test]
    fn solver_roots_start_with_the_crate_root() {
        let roots = solver_roots();
        assert_eq!(
            roots.first().map(PathBuf::as_path),
            Some(Path::new(env!("CARGO_MANIFEST_DIR"))),
            "the checkout must be the first place searched"
        );
    }

    #[test]
    fn local_install_is_found_below_a_root() {
        let dir = std::env::temp_dir().join(format!("keller-z3-local-{}", std::process::id()));
        let bin = dir.join(".z3").join("current").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join(z3_exe_name());
        std::fs::write(&exe, b"").unwrap();

        assert_eq!(local_z3_in_root(&dir), Some(exe));
        assert_eq!(local_z3_in_root(&dir.join("nested")), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn versioned_install_prefers_the_newest_release() {
        let dir = std::env::temp_dir().join(format!("keller-z3-vers-{}", std::process::id()));
        for version in ["4.15.0", "4.16.0"] {
            let bin = dir.join(".z3").join(version).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(bin.join(z3_exe_name()), b"").unwrap();
        }
        let newest = dir
            .join(".z3")
            .join("4.16.0")
            .join("bin")
            .join(z3_exe_name());
        assert_eq!(local_z3_in_root(&dir), Some(newest.clone()));
        // `.z3/current` is preferred over any version directory.
        let current_bin = dir.join(".z3").join("current").join("bin");
        std::fs::create_dir_all(&current_bin).unwrap();
        let current = current_bin.join(z3_exe_name());
        std::fs::write(&current, b"").unwrap();
        assert_eq!(local_z3_in_root(&dir), Some(current));

        let _ = std::fs::remove_dir_all(&dir);
    }
'''

p = 'src/vir/portfolio.rs'
with io.open(p, encoding='utf-8', newline='') as f:
    b = f.read()
crlf = '\r\n' in b
s = b.replace('\r\n', '\n')
assert s.rstrip().endswith('}')
idx = s.rstrip().rfind('}')
s = s[:idx] + TESTS.lstrip('\n') + '}\n'
if crlf:
    s = s.replace('\n', '\r\n')
with io.open(p, 'w', encoding='utf-8', newline='') as f:
    f.write(s)
print('portfolio patched')

# Workspace Rules — Keller-Verify

## Target & Language Folder Cleanup
- Every `target/` folder (and benchmark corpus/build folder) for a language that is **not currently being worked on** must be cleaned up.
- Keep only the active language's build/worktree folder(s) and shared `target/debug` / `target/release` artifacts needed for the current task.
- When finishing work on a language (or switching to another language), delete or clean stale per-language `target/*` folders before moving on.
- Never delete explicitly archived benchmark source repositories (e.g., `benchmarks/repos/kotlin/` and `benchmarks/repos/kotlin_blind20/`).

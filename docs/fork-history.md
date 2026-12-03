# Fork history: security review findings

This file tracks issues found while reviewing this fork for security, and which ones were fixed.
Each entry is labeled as a **security issue** or a **non-security bug**, since they were fixed (or
left open) under different standards: AGENTS.md rule 18 requires agent entry points to refuse file
access outside explicit roots, which is what the security fix below implements; the non-security
item below is a pre-existing code-quality issue, unrelated to this review's scope, and was left
alone per this repo's convention of not fixing unrelated pre-existing issues in the same change.

## 1. [SECURITY — FIXED] MCP automation server had no file-path confinement

**Severity:** High
**Status:** Fixed in this fork (`AGENTS.md` rule 18 already required this; the implementation was
simply missing).

**What was wrong:** `filmcraft-cli mcp` (the MCP/automation entry point agents drive) accepted
`command_run` / `command_batch` / `media_import` calls and forwarded any path they named straight
to engine commands (`file.import`, `file.saveAs`, `file.exportMedia`, and ~30 others) with **no
restriction on which files could be read or written**. `AGENTS.md` rule 18 ("Agent entry points
MUST refuse to start without `--automation-read-root` and `--automation-write-root` and refuse
file access outside them") was documented but not implemented — `docs/agents.md` even stated
plainly that "there are no folder-confinement flags... so the server can read and write wherever
the user can."

Because this server exists specifically to be driven by AI agents, a prompt injection reached
through imported media metadata, project files, or fetched content could direct an agent to read or
overwrite any file the OS user has access to (e.g. `file.saveAs` to an arbitrary path, or
`file.import`/`media_import` to read one).

**Fix:**
- Added mandatory, repeatable `--automation-read-root <dir>` / `--automation-write-root <dir>`
  CLI flags to `filmcraft-cli mcp`; the server now refuses to start without at least one of each
  ([apps/filmcraft-cli/src/main.rs](/d:/GAXON/filmcraft/apps/filmcraft-cli/src/main.rs:575)).
- Added `filmcraft_automation::PathPolicy`
  ([crates/automation/src/path_policy.rs](/d:/GAXON/filmcraft/crates/automation/src/path_policy.rs)),
  which canonicalizes the configured roots and checks every path parameter of every known
  file-touching engine command (`file.import`, `file.open`, `file.saveAs`, `file.exportMedia`,
  `captions.import/export`, `lut.import/export`, `media.relink`, `mediaBrowser.*`, and ~20 more) as
  a read or a write, rejecting anything outside the allowed roots. An unrecognized command with a
  `path`/`paths`/`destination`/`folder` parameter still gets a conservative fallback check, so a
  future command isn't silently unconfined.
- `FilmcraftMcp::run()` — the single chokepoint every MCP tool call goes through (`command_run`,
  `command_batch`, `media_import`, and the long-running export path in
  [crates/automation/src/long_job.rs](/d:/GAXON/filmcraft/crates/automation/src/long_job.rs)) —
  now checks the policy before dispatching to the engine
  ([crates/automation/src/server.rs](/d:/GAXON/filmcraft/crates/automation/src/server.rs)).
- The library API (`FilmcraftMcp::headless`/`::bridge`) still defaults to no policy, so in-process
  embedders/tests that enforce their own confinement aren't forced to change; `filmcraft-cli mcp`
  always attaches one via the new `.with_path_policy(...)` builder.
- Updated the integration test harness
  ([apps/filmcraft-cli/tests/it/workflows.rs](/d:/GAXON/filmcraft/apps/filmcraft-cli/tests/it/workflows.rs))
  to pass the now-mandatory roots.
- Added unit tests for the policy
  ([crates/automation/src/path_policy/tests.rs](/d:/GAXON/filmcraft/crates/automation/src/path_policy/tests.rs))
  and for the new repeatable-argument parsing
  ([apps/filmcraft-cli/src/args.rs](/d:/GAXON/filmcraft/apps/filmcraft-cli/src/args.rs)).

**Review follow-up (second pass over the staged fix):** the first version of the policy could still
be bypassed or failed open in these ways; all are fixed and covered by tests:
- `ui_control` forwarded any control-channel method untouched, and `engine.execute {command,
  params}` runs any engine command, so it skipped the policy entirely. `ui.screenshot {path}`
  could also write anywhere. `PathPolicy::check_control` now checks both.
- A path that did not exist yet and contained `..` (`<write-root>/new/../../x`) lost its `..`
  parts while being resolved, so it passed the check but could land outside the root on Windows.
  Paths containing `..` are now refused.
- Relative paths were resolved against the CLI's working directory, but in bridge mode the app
  opens them against its own. Relative paths are now refused.
- Non-string path values (numbers, objects, non-string array items) were silently skipped. They
  are now rejected.
- The generic `path`/`paths`/`destination`/`folder` check only ran for commands not in the table,
  so a listed command with an unlisted path key was unchecked. It now runs for every such key not
  already covered.
- The fallback for commands the tables don't list accepted a path in either root, so an unlisted
  command could write into a read-only root. It now requires a write root (refusing is the safe
  failure; add the command to the tables to let it read from a read root).
- `docs/agents.md` still said there were no confinement flags; it now documents them.
- The CLI integration test used `filmcraft_testkit::fixtures_root`, which does not exist; it now
  uses `filmcraft_testkit::fixtures::fixtures_root`.

**Verification:** `cargo build -p filmcraft-automation -p filmcraft-cli`,
`cargo test -p filmcraft-automation --lib` (44 passed), `cargo test -p filmcraft-cli` (22 unit +
23 integration passed), `cargo fmt --check -p filmcraft-automation -p filmcraft-cli`.
`cargo clippy` for these crates could not fully run — see item 3 below.

## 2. [SECURITY — PARTLY FIXED] Vulnerable `zip` dependency in the supply chain

**Severity:** Medium
**Status:** Partly fixed; the rest is blocked upstream.

`zip` 7.2.0 carries several RustSec advisories, most notably RUSTSEC-2026-0369 (critical):
`ZipArchive::extract()` can follow a symlink out of the destination directory. This repo never
calls `.extract()` (it reads entries in memory) and its inputs are SHA-256-verified downloads, so
it was not exploitable.

**Fixed:** `crates/tts` depends on `zip` 9 directly (`Cargo.lock` now resolves it to 9.x), and the
one call site in `crates/tts/src/kokoro/weights.rs` was adapted to the new `name()` signature
(it returns a `Result`). The `kokoro` feature builds and its voice-pack tests pass.

**Not fixed:** `zip` 7.2.0 is still in `Cargo.lock` as a dependency of `candle-core`. I tried
bumping `candle-core`/`candle-nn` to 0.11, and 0.11.1 *still* depends on `zip` 7.2.0, so it does
not help. It also added about 30 new crates (`tokenizers`, `derive_builder`, ...) whose licences
would need review under AGENTS.md rule 26. I reverted it. Removing the last `zip` 7 needs a
`candle-core` release that moves to `zip` 9, or a `[patch]`, which is a separate decision.

**Not done:** a `cargo-audit`/`cargo-deny` step. CI runs locally for now (see item 4), so run
`cargo audit` by hand until there is one.

## 3. [NON-SECURITY BUG — FIXED] Pre-existing clippy failures in `crates/engine/src/raw_settings.rs`

**Severity:** N/A (code quality, not a security issue)
**Status:** Fixed in this fork. They failed identically on `main` and blocked
`cargo clippy -- -D warnings` for every crate depending on `filmcraft-engine`, including
`filmcraft-automation` and `filmcraft-cli`.

- `clippy::collapsible_match` (the `Some("custom")` arm): clippy's suggested guard would have sent
  `whiteBalance: "custom"` into the `Some(o)` error arm when the guard is false, changing
  behaviour. It is now a guarded arm that returns the "needs `temperature`" error, followed by
  `Some("custom") => {}`.
- `clippy::nonminimal_bool` (the `is_set` closure): rewritten as
  `!(v.is_null() || *k == "reset" && *v == Value::Bool(false))`, which is logically equivalent.

**Verification:** `cargo clippy -p filmcraft-engine -p filmcraft-automation -p filmcraft-cli
--all-targets -- -D warnings` is clean. `cargo test -p filmcraft-engine raw_settings` (15 passed),
`cargo test -p filmcraft-automation --lib` (44 passed) and `cargo test -p filmcraft-cli`
(22 unit + 23 integration passed) pass.

## 4. [SECURITY FIX FOLLOW-UP — FIXED] `.mcp.json` and doc examples didn't pass the new mandatory roots

**Severity:** Low (breaks the documented quick-start, not an access-control gap — it fails *closed*)
**Status:** Fixed. Found while reviewing item 1's fix.

Item 1 made `filmcraft-cli mcp` refuse to start without `--automation-read-root` /
`--automation-write-root`. The repo's own [`.mcp.json`](/d:/GAXON/filmcraft/.mcp.json) (which
`docs/agents.md` tells Claude Code to use) and the two example command lines in
[docs/agents.md](/d:/GAXON/filmcraft/docs/agents.md) still invoked `mcp` without those flags, so
following the documented setup now fails immediately with the usage error (exit 2) added in item
1, instead of starting the server.

Verified before fixing: `filmcraft-cli mcp --demo` (no roots) exits 2 with the usage error;
`filmcraft-cli mcp --demo --automation-read-root . --automation-write-root .` starts normally
(reaches the MCP init handshake instead).

**Fix:** added `--automation-read-root .` / `--automation-write-root .` (the repository root,
since both tools are invoked with it as the working directory) to both entries in `.mcp.json`,
and updated the two example snippets in `docs/agents.md` to include the flags.

## 5. [PROCESS — DONE] GitHub Actions disabled; CI runs locally

This is a free GitHub account, so Actions is switched off for the repository and CI is run on this
machine. Before pushing, run for the crates you changed: `cargo fmt --check`,
`cargo clippy -p <crate> --all-targets -- -D warnings` and `cargo test -p <crate>`. `cargo xtask
ci` runs everything. The workflow files under `.github/workflows/` are untouched, so Actions can
be turned back on in the repository settings.

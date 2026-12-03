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
- `docs/agents.md` still said there were no confinement flags; it now documents them.
- The CLI integration test used `filmcraft_testkit::fixtures_root`, which does not exist; it now
  uses `filmcraft_testkit::fixtures::fixtures_root`.

**Verification:** `cargo build -p filmcraft-automation -p filmcraft-cli`,
`cargo test -p filmcraft-automation --lib` (44 passed), `cargo test -p filmcraft-cli` (22 unit +
23 integration passed), `cargo fmt --check -p filmcraft-automation -p filmcraft-cli`.
`cargo clippy` for these crates could not fully run — see item 3 below.

## 2. [SECURITY — PARTLY FIXED] Vulnerable `zip` dependency in the supply chain

**Severity:** Medium
**Status:** Partly fixed. `crates/tts` now depends on `zip` 9 directly (the one call site in
`crates/tts/src/kokoro/weights.rs` was adapted to the new `name()` signature). `zip` 7.2.0 is still
in `Cargo.lock` as a transitive dependency of `candle-core`, so the vulnerable version is not yet
gone; that needs a `candle-core` upgrade or a patch. There is still no `cargo-audit`/`cargo-deny`
step in CI. Per AGENTS.md rule 17 that goes in its own PR.

`zip` 7.2.0 carries several RustSec advisories, most notably RUSTSEC-2026-0369 (critical):
`ZipArchive::extract()` can follow a symlink out of the destination directory. This repo never
calls `.extract()` (it reads entries in memory) and its inputs are SHA-256-verified downloads, so
it was not exploitable.

## 3. [NON-SECURITY BUG — found, not fixed] Pre-existing clippy failures in `crates/engine/src/raw_settings.rs`

**Severity:** N/A (code quality, not a security issue)
**Status:** Left open — pre-existing on `main`, unrelated to this review's scope, and out of scope
for this change per this repo's convention of not fixing unrelated pre-existing issues alongside a
different fix.

While validating the fix for issue 1 with `cargo clippy -p filmcraft-automation -p filmcraft-cli
--all-targets -- -D warnings`, the build failed inside the shared dependency `filmcraft-engine`
(not a crate touched by this change):

- `clippy::collapsible_match` at `crates/engine/src/raw_settings.rs:138` ("this `if` can be
  collapsed into the outer `match`").
- `clippy::nonminimal_bool` at `crates/engine/src/raw_settings.rs:184` ("this boolean expression
  can be simplified").

This was confirmed to already fail identically on `main` before any change in this session (via
`git stash` + `cargo clippy -p filmcraft-engine --lib -- -D warnings`), so it is not a regression
introduced here. It blocks a full clippy run for every crate that depends on `filmcraft-engine`
(including `filmcraft-automation` and `filmcraft-cli`), so clippy could not be reported as passing
for the crates changed above — only `cargo build`, `cargo test`, and `cargo fmt --check` were run
to completion. This is purely a lint/code-quality nit (not a vulnerability) and should be fixed in
its own, separate PR.

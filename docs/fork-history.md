# Fork history: security review findings

> **Upstream policy:** we only pull changes from `upstream/main`, not other users' upstream
> branches, forks or tags. The `upstream` remote fetches `main` only, with no tags. Every pulled
> change gets a security review first.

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

## 6. [SECURITY REVIEW — DONE, follow-ups in item 7] Merge of `upstream/main` (2026-12-19)

Merged `upstream/main` (3,791 commits, 986 files) on branch `merge-upstream-2026-12-19`. Only
`upstream/main` was merged (see the policy at the top), committed as `3c44a99cf` and pushed to
`origin/main`. The "still open" items below were followed up in item 7.

**Conflicts, and how they were resolved**
- `Cargo.lock`, `crates/tts/Cargo.toml`: took upstream (`zip` 9.9.0, `candle` 0.11.1). This removes
  the 8 `zip` 7.2.0 advisories listed in item 2. Cargo.lock now has a single `zip`.
- `mcp` arguments, `server.rs`, `docs/agents.md`: upstream added a live-window mode (plain `mcp`
  finds the open app through a token and connection file) and still has **no** path confinement
  (its docs say so). Our rule 18 fix was kept and applied to the new code:
  - roots are required in every mode (live, headless, bridge);
  - the policy check now sits in `run_on`, which `command_run`, `command_batch` and long exports all
    go through. Upstream's batch and export code calls `run_on` directly, so a check only in
    `run` would have missed them;
  - `agent_folders` reports `confined: true` and the roots when a policy is set (upstream
    hardcodes `false`).
- Upstream's `mcp_window_options` test started `mcp` without roots, so five of its calls passed
  only because of the missing-roots usage error. They now pass roots and test what they say.

**Review findings**
- **[FIXED] `PathPolicy` did not check `dir`.** `clip.extractAudio`, `audio.voiceover.stop`,
  `tts.create` and `tts.edit` write to `dir`, or when it is omitted to a folder next to the project
  or source media, outside the write roots. `dir` is now a checked key, and these four commands
  must be given one. Tests added. Other path-like keys were only grepped for, not exhaustively
  audited; `edit.pasteMedia` also writes pasted clipboard images to a default folder and is not
  covered.
- **[OPEN] Confinement is client-side.** The roots are enforced only in `filmcraft-cli mcp`. A
  process of the same user can read the app's owner-only token file and drive the app directly, so
  an agent with a shell tool bypasses rule 18. Fixing it needs enforcement in the app's agent
  server (storytold/craft-libs); until then rule 18 covers the MCP front end only.
- **Live link authentication: sound.** 32-byte random token, mutual HMAC-SHA256 handshake with
  fresh nonces, owner-only token file, loopback only. Code is in craft-libs rev 52b9746.
- **`crates/platform` `unsafe`: no vulnerability found.** `allow(unsafe_code)` stays inside
  `crates/platform`. To follow up: `qsv/session.rs` and `nvenc/gpu.rs` each look one `SAFETY`
  comment short, ADR 0001 may not list `qsv`, and the Vulkan–CUDA interop and the new
  `unsafe impl Send/Sync` on the QSV types were only skimmed.
- **Dependencies.** All git dependencies are `storytold`, with one `craft-libs` rev. About 150 new
  crates.io crates. `cargo audit` on the new lock shows 16 advisories, none new. Still open:
  `rmcp` 3.6.0 (RUSTSEC-2026-0457, -0462), `serde_json` 1.0.154 and `url` 2.5.8 (both reachable with
  untrusted input), `rustls-webpki`, `curve25519-dalek` 4.1.3, `crypto-bigint`, `rsa`. Licences of
  `notify` 9 (CC0 or Artistic-2.0) and `webpki-roots` (MPL-2.0 or CDLA) need checking against
  standards/licences.md (rule 26); `fmv-macos-events` is an unfamiliar crate.
- **Workflows (not changed here; Actions is off).** Upstream's workflows call
  `craft-common-actions/.github/workflows/*@main`, unpinned, including a new release job that pushes
  to ghcr.io with `packages: write`. Review before turning Actions back on (rule 17: its own PR).

**Checks that ran**
- `cargo test -p filmcraft-automation --lib` 57 passed; `cargo test -p filmcraft-cli` 24 unit + 30
  integration passed; `cargo fmt --check` and `cargo xtask layers` clean.
- `cargo clippy -D warnings` did **not** pass: it stops on upstream's `clippy::collapsible_match`
  in `crates/format/src/lib.rs:166` (and one in `filmcraft-edit`), which this merge did not write.
  Linting our two crates without `-D` shows no warnings. Not run: `cargo xtask wasm`,
  `cargo xtask ci`, `cargo audit` on our own, and tests for the other crates.

## 7. Follow-ups from item 6 (2026-12-19)

**a. Client-side enforcement — [OPEN, documented; fix belongs in craft-libs].** Not fixable in this
repository. `ControlRequest` (craft-libs rev 52b9746, `crates/control/src/request.rs`) carries no
origin and no roots, and the roots are `filmcraft-cli` arguments that never reach the app, so
the app cannot tell a confined `mcp` session from a raw `--control` client. A check in `ui-egui`
would either do nothing or break `--control`. What was done: `docs/agents.md` now states that the
roots are enforced in `filmcraft-cli mcp` only. What the fix needs (storytold/craft-libs, then a
`rev` bump here as its own PR, rule 10): the CLI sends its roots in the agent-link handshake, and the
agent link refuses requests outside them before they reach the app, for that connection only, with
`--control` unchanged. Reported privately (rule 20) on 2026-12-19 as GHSA-x4qv-gpqc-96q2 on storytold/craft-libs; state: triage. No public issue.

**b. Advisories — [FIXED, partly].**
- `rmcp` 3.6.0 → 3.16.0 (RUSTSEC-2026-0457, -0462), `serde_json` 1.0.154 → 1.0.157 (-0649, -0650,
  -0659), `url` 2.5.8 → 2.5.9 (-0592), `rustls-webpki` 0.103.15 → 0.103.17 and `webpki-root-certs`
  1.0.9 → 1.0.12. The `rmcp` requirement in `crates/automation/Cargo.toml` is now `3.9`. It built
  with no code changes; automation (57) and CLI (24 + 30) tests pass.
- Still open (`cargo audit`: 8 vulnerabilities, none new): `rustls-webpki` 0.102.8 (5 advisories) and
  `rsa` 0.9.10 come from `rustls-rustcrypto 0.0.2-alpha`, the TLS provider of the `tts` `download`
  feature, whose only newer release is a pre-release (`0.1.0-pre.0`); I did not switch it. The
  downloader verifies certificates through the platform verifier, but I did not trace whether the
  old `webpki` is on that path. `curve25519-dalek` 4.1.3 comes from `ed25519-dalek` 2.2 (also in
  craft-libs' `craft-update`), and `crypto-bigint` 0.5.5 from the `p256`/`p384` stack. Only
  fixable by upstream releases or a craft-libs bump.

**c. Workflows — [FIXED, partly].** 24 `craft-common-actions/...@main` references in
`.github/workflows/` are pinned to commit `9a8686ae` (that repo's `main` on 2026-12-19), including
`publish-flatpak-oci` (`packages: write`). **Left on `@main`:** the nightly producer and signer
callers, the stable `release.yml` caller and `nightly-signing-policy.json`, because upstream's
`packaging/nightly-release-tests.py` requires them to be (the signing trust chain is a contract with
the org's signer). That test file fails the same 11 tests before and after this change (checked
against the unmodified tree). Not verified: the YAML was edited as text and not parsed (no PyYAML
here, no `actionlint`), and nothing has run, since Actions is off. The pin is not self-updating:
after reviewing new commits in craft-common-actions, bump the SHA by hand. The workflow change is its
own commit (rule 17).

**d. Publication.** Pushed to `origin/main` (guideaxon/filmcraft) on 2026-12-19: the merge
(`3c44a99cf`), then the advisory bumps, workflow pins and docs (`6f7934227`), then the record of the
private craft-libs advisory GHSA-x4qv-gpqc-96q2 (item 7a; commit `af27249b1`, pushed with this note).
The advisory is private to the reporter and the craft-libs maintainers. When craft-libs ships a
fix, bump the `rev` here as its own change and close item 7a.

# Contributing to CheckMate

This is the English summary of [CONTRIBUTING.md](CONTRIBUTING.md). If the two
disagree, the French guide is authoritative.

By participating, you agree to the [Code of Conduct](CODE_OF_CONDUCT.md). For a
security issue, do not open a public issue: follow the
[security policy](SECURITY.md).

## Contribution licence

CheckMate is released under the MIT licence (see [LICENSE](LICENSE)). By opening
a pull request, you agree that your contribution is published under that same
MIT licence.

No DCO or CLA is required. By submitting a contribution, you simply certify that
you wrote it or have the right to submit it.

## Scope and status

- `watcher/`: the Python watcher, CLI and local dashboard. Actively maintained.
- `emulator/`: the CESAR test server. Maintained as a testing tool.
- `ui/`: experimental Rust/egui dashboard. Not maintained for release; changes
  are welcome but it is not part of the shipped product.

Pull requests must stay within this scope. Problems with the CESAR website itself
are out of scope.

## Development environment

Requirements:

- a recent Rust toolchain (edition 2024), for `rust/` and `ui/`;
- Python 3.13 for the CESAR emulator and tooling scripts;
- Chromium, Google Chrome or Microsoft Edge for browser tests;
- on Windows, Inno Setup only to build the installer.

Install and check:

```bash
cd rust
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

To iterate on a real page without an attendance slot,
`./scripts/dev-scenario.sh path/to/capture` serves a capture and runs a full
watcher cycle: see [Tester avec une capture CESAR](emulator/docs/tester-sans-cesar.md).

End-to-end signature tests need Chromium and start the CESAR emulator
themselves. CI runs them:

```bash
cd rust
chrome="$(cargo run -q -p checkmate-browser --example install_chromium -- target/chromium)"
CHECKMATE_CHROMIUM_TEST=1 CHECKMATE_CHROMIUM_PATH="$chrome" \
  cargo test -p checkmate-browser --test sign_emulator -- --test-threads=1
```

## Capturing a real CESAR session

Bugs that only show up in real conditions (a signature reduced to a single
point, clicks interrupting the stroke, Windows animations) are reproduced from
captures of real pages. This is a maintainer task: it needs a CESAR account and
an attendance slot whose presence does not matter.

The capture command is not ported to the Rust CLI yet (known gap: the
sanitizing helpers live in `checkmate-core/src/capture.rs`).

The evening-check absences page is captured separately, without Playwright:
`checkmate veille capture --output captures/absences`. The procedure and storage
rules are described in
[`watcher/docs/capture-absences.md`](watcher/docs/capture-absences.md). A raw
capture is never committed.

Five steps are captured, each confirmed with Enter: login page, dashboard with
the attendance button, signature popup opened, confirmation message shown, then
the dashboard after closing the message. The script stores the page HTML, static
resources in `assets/`, a `network.har` file and a Playwright `trace.zip`.

In the real flow, the page without the button is the same before attendance is
launched and after signing. It is therefore used as the default (closed) state
and as the signed state; the page with the button is the "attendance open" state.
`pages/signature.html` and `pages/confirmation.html` are kept as reference for
writing the `harness.js`, but they are not served as routes.

Storage rules:

- `captures/` is git-ignored: a raw capture is never committed;
- never capture or commit a page showing other students' attendance unmasked,
  use `--mask`;
- sanitizing runs right after capture: asset references rewritten to
  `/assets/`, the login form action rewritten to `/connexion`, cookies and
  tokens removed from the HAR, response bodies dropped;
- only the sanitized `scenario.json`, `pages/`, `assets/` and `harness.js` may be
  versioned, and only as a test fixture;
- captures are dated: CESAR can change without notice, capture again when the
  default selectors stop matching.

Replay with `python emulator/server.py --scenario captures/<date>`.

The generated `harness.js` is a template: on a real CESAR, adapt it to open the
modal, draw and post to `/api/signature`.

## Workflow

1. Create a branch from `main`: `feat/...`, `fix/...`, `docs/...`, `ci/...` or
   `chore/...`.
2. Develop and verify locally.
3. Push to your fork and open a pull request against `main`.
4. Fill in the PR template: describe the change and list the checks you ran.
5. Address review comments and failing checks. The maintainer merges after
   review.

A feature is first merged into `beta`, then stabilised into `main`. Never push
directly to `main` and never rewrite its history.

## Commit conventions

Each commit is one coherent unit and starts with a prefix: `feat:`, `fix:`,
`docs:`, `style:`, `refactor:`, `perf:`, `test:`, `build:`, `ci:`, `chore:` or
`revert:`.

Pull request titles follow the same format, for example
`feat: add the beta channel to the dashboard`. The `PR title` workflow rejects
non-conforming titles.

## What a pull request should contain

- a description of the problem and the solution;
- the commands you ran and their result;
- documentation updates when behaviour changes;
- tests for any new behaviour;
- no secret, personal data or real identifier.

## AI disclosure

If an issue, pull request or comment is written by an AI assistant, say so
explicitly. State what a human actually ran, tested or verified. Never imply
human validation that did not happen.

## Release channels, tags and mandatory markers

- `main`: stable releases, used by the `stable` channel.
- `beta`: upcoming releases, published as prereleases, used by the `beta`
  channel.

Release tags use the `watcher-v` prefix:

- beta: `watcher-v0.6.0-beta.1`, then `watcher-v0.6.0-beta.2`
- release candidate: `watcher-v1.0.0-rc.1`, then `watcher-v1.0.0-rc.2`
- stable: `watcher-v0.6.0`

A beta sorts before its stable version (`0.6.0-beta.1 < 0.6.0`); a release
candidate sits between them (`0.6.0-beta.2 < 0.6.0-rc.1 < 0.6.0`). Both suffixes
share the beta channel, are published as prereleases, and are built from
`beta`.

### Temporary dual publication for 0.x and 1.0

While 1.0 ships, two artifact families coexist:

- stable `0.x` releases are still published from `main` with the Python
  artifacts; the stable channel does not change;
- `1.x` releases are published as Rust. Betas come from `beta`, stable versions
  from `main`.

The release workflow derives one family per version from the major number:
`python` for `0.x`, `rust` from `1.0`. A `0.x` tag pushed on `beta` is rejected,
so an existing Python release is never replaced. The same rule is available
through `checkmate release-channel watcher-vX.Y.Z` (the `family` field), and the
two families never share a tag.

Every version bump must update `.github/release-markers.txt` in the same commit:

```
CHECKMATE-MIGRATION: 0
CHECKMATE-REQUIRED: 0
```

- `CHECKMATE-MIGRATION`: the release migrates data or a format irreversibly.
  Use `0` when no migration applies, otherwise a short reason. The updater
  installs the oldest unapplied migration first, restarts, then continues.
- `CHECKMATE-REQUIRED`: a mandatory minimum version. Use `0` when no constraint
  applies, otherwise a short reason shown to the user. An older installation is
  blocked at startup, the dashboard offers installation, and `run --once` exits
  with code 3. A network failure leaves the application usable.

Missing or empty markers fail the release workflow. A non-zero marker routes
publication through the `release-manual` GitHub environment and waits for human
approval. After that release, reset both values to `0` in the next version bump.

The workflow also uses `release-auto` for releases whose markers are both `0`.
Both environments must restrict deployments to the `watcher-v*` tag. A missing
`release-manual` environment is dangerous: GitHub creates it without protection
rules, which disables the manual approval gate. The full setup commands are in
[the French contribution guide](CONTRIBUTING.md#environnements-github-de-publication).

Release checklist:

1. `VERSION` is the single source of truth: run
   `python3 scripts/set_version.py X.Y.Z` to update `rust/Cargo.toml` and
   `rust/Cargo.lock`. `python3 scripts/set_version.py --check` verifies
   alignment, as CI does.
2. Set the two markers for this release.
3. For a stable or release candidate major or minor release, add its summary to
   `rust/crates/checkmate-platform/assets/release_notes.json`: title, overview, measured
   gains and accessible explanations. The `teaser` field contains the short
   summary shown before installation. A version without a summary does not open
   the what's-new popup. Betas never open this popup; a release candidate may open
   it to announce a new major or minor version.
4. Run the local checks.
5. Tag `beta` for a beta or release candidate, or `main` for a stable after beta
   stabilisation.
6. Follow the `Release` workflow and approve `release-manual` when requested.
7. Verify the prerelease flag, Windows and Linux assets, and `SHA256SUMS.txt`.
8. Test the published installation, then reset non-zero markers for the next
   release.

Never create a tag or release without human validation.

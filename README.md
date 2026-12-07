<p align="center">
  <img src="assets/branding/retrogamesync-banner.png" alt="RetroGameSync logo" width="720">
</p>

# RetroGameSync

**Your games. Your saves. Your cloud.**

RetroGameSync is an independent, open-source tool for backing up, restoring and (later) syncing
emulator saves across devices. It works locally, with a self-hosted server, or with an optional
official cloud. The official cloud is never required, and the tool makes no hidden connections.

The first supported emulator is [PCSX2](https://pcsx2.net/). PCSX2 is not modified in any way;
everything emulator-specific lives behind an adapter.

> **Status: Phase 1, local proof of concept, with a Windows beta of the desktop app.** Everything
> runs on one machine unless you pair it with your own RetroGameSync server (upload and download
> of saves, ADR-0006). Use it only with test data or with saves you have backed up elsewhere.

## Safety first

The project's top rule: *never compromise the integrity of a user's game save for the sake of
sync convenience.* Concretely:

- Nothing is overwritten without a restorable, verified backup taken first.
- The only version of a save is never deleted automatically.
- Memory cards are never touched while PCSX2 is running.
- Changes are detected by SHA-256 content hashes, never by timestamps.
- Restores are staged, verified, swapped as a whole and journaled, so a crash or power loss leaves
  either the old or the new version, never a mix.
- On conflict both versions are kept; binary data is never merged.

## What works today

| Command | Purpose |
|---|---|
| `rgs scan` | Find the PCSX2 data folder, memory cards, slots and save units; report problems (read-only) |
| `rgs status` | Compare every save with its latest backup |
| `rgs snapshot` | Back up new or changed saves into the local store |
| `rgs saves` | List the saves on every card with their titles (also inside raw card images) |
| `rgs history` | List stored versions |
| `rgs verify` | Re-check every stored version |
| `rgs restore --snapshot <id>` | Put a stored version back (shows the plan; `--yes` to do it) |
| `rgs export --snapshot <id> --to <path>` | Write a version to a new file/folder (never overwrites) |
| `rgs launch [--game <image>]` | Back up, start PCSX2, wait for it to exit, back up again |
| `rgs watch` | Back up after every PCSX2 session you start yourself (early skeleton) |
| `rgs orphan --card <name>` | Resolve a crash leftover (`.binx`) that PCSX2 would otherwise overwrite |
| `rgs recover` | Finish or roll back a restore that was interrupted |
| `rgs server pair <url>` | Optional: pair with a self-hosted RetroGameSync server (code shown here, entered in its dashboard) |
| `rgs server push` / `status` / `unpair` | Upload new versions to the paired server; show or remove the pairing |
| `rgs server pull [--yes]` | Take over newer server versions of saves unchanged here (backup first, verified restore); `server auto-pull on` does it before `launch` |

**Desktop app (early):** `retrogamesync` shows cards, saves (text only, no game images), backup status and stored
versions, backs up on request and restores a version after a confirmation dialog. "Spielen" starts
the matching game (found via PCSX2's own game list, or a file you pick once) in a guarded session:
back up, run PCSX2, back up again; a "Spiele" page lists all games from PCSX2's game list, also
those without a save yet. The UI is German. It uses the same
checked code path as the CLI (ADR-0004). On first start it asks which PCSX2 data folder to use and
changes nothing before you confirm; Settings and About pages, a log file and a German user guide
([docs/user-guide-de.md](docs/user-guide-de.md)) are part of the Windows beta (ADR-0005). The
location options of the CLI still work and skip the setup, e.g.
`retrogamesync --data-root "C:\path\to\PCSX2"`.

Supported PCSX2 card types: raw `.ps2` / `.mcd` / `.mcr`, no-ECC `.bin` / `.mc2`, PS1 cards, and
folder memory cards (synced per save directory). Validated against PCSX2 2.8.2 on Windows; see
[docs/phase1/results.md](docs/phase1/results.md).

## Building

Requires Rust 1.89 or newer (the desktop app: 1.92). On Windows, the MSVC toolchain (Visual Studio Build Tools with the
C++ workload) is needed because SQLite is compiled from source.

```
cargo build --release
cargo test
```

The binaries are `target/release/rgs` (CLI) and `target/release/retrogamesync` (desktop app, Tauri 2;
needs the WebView2 runtime on Windows, WebKitGTK on Linux). The Windows installer is built with
the Tauri CLI (`cargo install tauri-cli --version "^2" --locked`, then `cargo tauri build` in
`crates/rgs-gui`); after changing dependencies, regenerate the license notices with
`tools/third-party-notices.ps1`.

GitHub Actions: `ci.yml` checks formatting, tests (Windows, Linux), Clippy (report only), the
minimum Rust version and the license notices; `windows-installer.yml` builds the installer on
demand or for a `v*` tag and keeps it as an artifact with a SHA-256 checksum. For a tag it also
creates a draft GitHub release, which the maintainer publishes by hand. The installer is not
signed yet.

## Usage example

```
# Look at a PCSX2 data folder without changing anything
rgs scan --data-root "C:\path\to\PCSX2"

# Play a game with automatic backups before and after the session
rgs launch --data-root "C:\path\to\PCSX2" --game "D:\Games\game.chd"

# Show stored versions and restore one (the current save is backed up first)
rgs history --data-root "C:\path\to\PCSX2"
rgs restore --data-root "C:\path\to\PCSX2" --snapshot 12 --yes
```

Without `--data-root`/`--datapath`, the OS default PCSX2 folder is used. Backups are kept in
`<local app data>/RetroGameSync` unless `--state <dir>` is given.

## Repository layout

```
crates/
  rgs-adapter-api/  emulator-independent types and adapter trait
  rgs-core/         hashing, snapshot store, state database, restore, conflicts, session lock
  rgs-pcsx2/        PCSX2 adapter (independent reimplementation, no PCSX2 code)
  rgs-app/          services shared by CLI and app (the only write path) and the save overview
  rgs-remote/       optional sync with a self-hosted server: pairing, device auth, upload
  rgs-cli/          the `rgs` command
  rgs-gui/          the `retrogamesync` desktop app (Tauri 2, plain HTML/CSS/JS in ui/)
docs/               architecture, plan, ADRs, dependency register, test results
tools/phase0/       PowerShell harness used for runtime validation
tools/third-party-notices.ps1  license notices shown in the app
assets/branding/    logo (banner) and app icon sources
```

## Documentation

- [Architecture proposal](docs/architecture-proposal.md)
- [Phase 0/1 plan](docs/plan-phase0-phase1.md)
- [Architecture decisions](docs/adr/)
- [Dependencies and licenses](docs/dependencies.md)

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md), [SECURITY.md](SECURITY.md) and the
[Code of Conduct](CODE_OF_CONDUCT.md).

## License

RetroGameSync is licensed under the GNU Affero General Public License v3.0 or later
([LICENSE](LICENSE)). PCSX2 is a separate project under the GPL-3.0-or-later; RetroGameSync
contains no PCSX2 code. Never share BIOS files or game images through this project.

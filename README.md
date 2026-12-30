RatioMaster.RUST
================

RatioMaster.RUST is a small application that fakes the upload and download stats of torrents to almost all BitTorrent
trackers. It runs on Windows, Linux and macOS.

It does NOT rely on your BitTorrent client and it does NOT download or upload any file content: it only announces to
the trackers the way a real client would, byte for byte.

It is a rewrite in Rust, with a native [Slint](https://slint.dev) interface, of
[RatioMaster.NET](https://github.com/tbavard/RatioMaster.NET) 2.3.4. Both are separate applications: they keep their
own settings, and RatioMaster.NET never updates itself to this one.

## Features

- Emulation of 25 client versions in 8 families (uTorrent, BitTorrent, qBittorrent, Transmission, Deluge, rTorrent,
  BitComet, Vuze): peer id and key algorithms, headers in the client's order, query format and escaping
  (see `crates/core/data/clients.json`)
- Several torrents at once, with live upload/download counters, ratio and swarm size
- A status dot for each torrent, filters by status (active, errors, stopped) with their counts, a search box, sorting
  and the total speeds
- HTTP, HTTPS and UDP trackers, with failover to the next tracker of the torrent
- Random speed variation every second and/or at every announce
- Automatic stop conditions (time, uploaded, downloaded, seeders, leechers, leechers per seeder, ratio over all runs)
- Totals and ratio kept across runs, torrents resumed at launch, optional start at login and desktop notifications
- HTTP, SOCKS4, SOCKS4a and SOCKS5 proxies
- Reading the peer id and key of a running client from its memory (Windows and Linux)
- Optional listener answering BitTorrent handshakes on the announced port
- Minimize or close to the notification area (menu bar on macOS, system tray on Linux)
- Light and dark themes, following the system by default
- Updates from the GitHub releases, signed and checked before they are installed

## Performance

Measured on Windows 11 (AMD Threadripper PRO 5945WX, 128 GB), with the published builds, the window open, and 100
torrents announcing every minute to a local tracker. Memory is the private working set of every process of the
application (what the Task Manager shows), processor time is the share of one core over two minutes.

| | RatioMaster.NET 2.3.4 (WinUI 3) | RatioMaster.RUST 1.0.0-beta.1 (Tauri) | RatioMaster.RUST (Slint) |
|---|---|---|---|
| Download | 94 MB | 4.5 MB | 9.5 MB |
| Installed size | 235 MB, 532 files | 18 MB | 25 MB, 1 program |
| Window shown, no torrent | 0.74 s | 0.70 s | **0.23 s** |
| Window shown, 100 torrents | 1.5 s | 1.5 s | **1.0 s** |
| Memory, no torrent | 48 MB | 81 MB | **7 MB** |
| Memory, 100 torrents | 102 MB | 198 MB | **15 MB** |
| Processor, 100 torrents | 3.4 % | 4.0 % | **1.5 %** |
| Threads, 100 torrents | 117 | 273 (8 processes) | **8** |
| Clean exit, 100 torrents | 0.39 s | 0.11 s | 0.25 s |

The three versions sent the same 700 requests to the tracker during each run.

## Repository layout

| Folder | Content |
|---|---|
| `crates/core` | UI-free library: bencode, torrent files, client emulation, HTTP/UDP tracker transport, proxies, peer listener, announce engine, release discovery |
| `crates/app` | UI-free application services: settings, torrent list and its views, log, imports, memory reader, update policy |
| `desktop` | The application: the Slint interface (`desktop/ui`), the window, tray, notifications, start at login, single instance, updates, end of session |
| `scripts` | Release helpers used by the GitHub workflow |

## Building

Requirements: Rust (stable, see `rust-toolchain.toml`). On Linux:

```
sudo apt install libgtk-3-dev libayatana-appindicator3-dev libxdo-dev libfontconfig1-dev libxkbcommon-dev libwayland-dev
```

Then:

```
cargo test --workspace
cargo run -p ratiomaster
```

The installers are made by [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) from the release build
(see `.github/workflows/release.yml`). `RATIOMASTER_DATA_DIR` makes the application use another data folder, for
tests.

For manual checks, `cargo run -p ratiomaster-core --example fake_tracker -- 6969` starts a local tracker that prints
every request it receives; use torrents announcing to `http://127.0.0.1:6969/announce`.

## Releases

A release has, for every system, an installer that can also update an existing installation:

| System | Files |
|---|---|
| Windows | `RatioMaster.RUST_<version>_x64-setup.exe` (NSIS, installed for the current user) |
| Linux | `RatioMaster.RUST_<version>_amd64.AppImage`, `RatioMaster.RUST_<version>_amd64.deb` |
| macOS | `RatioMaster.RUST_<version>_universal.dmg` (Apple silicon and Intel), `RatioMaster.RUST_<version>_universal.app.tar.gz` (for updates) |

plus `latest.json`, the signed manifest the updater reads, and `SHA256SUMS.txt`.

To publish a version:

1. Set `version` in `[workspace.package]` of `Cargo.toml`, and describe the changes under a `## <version>` heading
   in `CHANGELOG.md`.
2. Commit, then create and push a tag named `v<version>`:

   ```
   git tag -a v1.0.0 -m "RatioMaster.RUST 1.0.0"
   git push origin v1.0.0
   ```

The `Release` workflow checks that the tag matches the version, takes the notes from `CHANGELOG.md` (it fails when
the section is missing), builds and signs the installers on Windows, Linux and macOS, writes `latest.json` and
`SHA256SUMS.txt`, and creates the release. The build jobs have read-only rights; only the last job, which runs no
build code, may create the release. A tag with a suffix (for example `v1.1.0-beta.1`) is published as a pre-release.

The updates are signed with a minisign key, in the format of the Tauri signer (the workflow signs with it). The workflow
needs two repository secrets: `TAURI_SIGNING_PRIVATE_KEY` (the content of the private key) and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (empty when the key has no password). The public key is in
`desktop/src/install.rs`. Keep a copy of the private key: without it, existing installations can no longer be updated.

The binaries are not code-signed. Windows SmartScreen may warn on the first launch. On macOS, the application is
signed ad hoc but not notarized: open it with a right-click > Open the first time, or run
`xattr -dr com.apple.quarantine /Applications/RatioMaster.RUST.app`.

## Updates

RatioMaster.RUST looks for a newer version on the GitHub releases a few seconds after it starts (this can be turned
off in the settings; pre-releases are only offered on request or when you already run one). When a version is
available, a bar offers to:

- **Install and restart**: the installer of your system and its signature are downloaded from the release (it can
  be cancelled, and fails if nothing arrives for 30 seconds), the signature is checked, the torrents are stopped properly, then the new version is
  installed and started. A `.deb` installation asks for your password.
- **Release notes**: opens the release page.
- **Skip this version**: stops offering this version. A newer version is still offered, and *About > Check for
  updates* always reports it.

A copy that does not come from an installer (a development build, for example) only gets the link to the release page.

## Data

The settings (`settings.json`), the list of torrents (`torrents.json`, with a private copy of each `.torrent` file in
`torrents`) and an optional `clients.json` are kept in:

| System | Folder |
|---|---|
| Windows | `%AppData%\io.github.tbavard.ratiomaster-rust` |
| Linux | `~/.local/share/io.github.tbavard.ratiomaster-rust` |
| macOS | `~/Library/Application Support/io.github.tbavard.ratiomaster-rust` |

`crash.log` is in the log folder of the system (`%LocalAppData%\io.github.tbavard.ratiomaster-rust\logs` on Windows).
The proxy password is kept in the keyring of the system (Credential Manager, Keychain, Secret Service); when Linux has
no keyring, it goes to `secrets.json`, readable by you only.

On the first start, RatioMaster.RUST imports once the settings, the torrents and `clients.json` of RatioMaster.NET 2.x
(or else the settings of the older Windows Forms version). Those files are only read, and imported torrents are not
started, so both applications never announce the same torrent at once.

## Platform notes

- The program is `ratiomaster-rust` (`ratiomaster-rust.exe` on Windows); the shortcuts and the macOS application are
  named RatioMaster.RUST.

- Linux: the tray icon needs AppIndicator support (on GNOME, an extension such as AppIndicator Support). Without it,
  the window is never hidden.
- Linux: reading a running client needs `kernel.yama.ptrace_scope` set to 0, or the `CAP_SYS_PTRACE` capability.
- macOS: reading a running client is not available, as the system does not let applications read the memory of
  others.

## Credits

RatioMaster.NET was created by [Nikolay Kostov](https://github.com/NikolayIT/RatioMaster.NET) (`HISTORY.TXT` keeps the
history of the original program). This version keeps the original idea and its list of emulated clients, and is
released under the same MIT license, which keeps the original copyright notice.

The interface is made with [Slint](https://slint.dev), used under its royalty-free license (see the About page).

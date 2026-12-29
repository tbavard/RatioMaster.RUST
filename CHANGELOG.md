# Changelog

RatioMaster.RUST continues RatioMaster.NET 2.3.4 as a separate application; see the history of RatioMaster.NET for
earlier versions.

## 1.0.0

- Rewrite of RatioMaster.NET 2.3.4 in Rust with a Tauri 2 and Svelte 5 interface, for Windows, Linux and macOS.
- Every feature of 2.3.4 is kept: the 25 client profiles and their byte-for-byte requests, HTTP, HTTPS and UDP
  trackers, proxies, the peer listener, the announce rules (failover, backoff, retry hints, tracker id, completed sent
  again, stopped only to trackers that accepted the torrent), speed variation, stop conditions, totals across runs,
  resume at launch, the log page, the tray, notifications, start at login and the update bar.
- Installers for each system (NSIS, AppImage and deb, universal dmg) and signed in-app updates.
- On the first start, the settings, torrents and clients.json of RatioMaster.NET 2.x are imported once.
- The proxy password is kept in the keyring of the system.
- Tracker answers compressed with brotli or zstd are decoded, as some profiles announce they accept them.
- `.torrent` files given on the command line or to a second launch are added; on macOS, "Open With" works too.
- The "next in" delay of the log shows hours instead of starting again at 00:00 after one hour.
- A start at login that the system refuses puts the switch back.
- Reading a running client works on Windows and Linux; macOS does not allow it.

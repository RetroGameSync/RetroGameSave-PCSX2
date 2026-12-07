# External dependencies and licenses

Every external dependency is listed here with its license and an AGPL-3.0-or-later compatibility
verdict (ADR-0001), including tools and reference material.

Add an entry **before** a dependency is introduced.

## Runtime / library dependencies (shipped or linked)

Direct dependencies (declared in the workspace `Cargo.toml`):

| Crate | Version req | License | Used by | Purpose | Compatible |
|---|---|---|---|---|---|
| `sha2` (RustCrypto) | 0.10 | MIT OR Apache-2.0 | rgs-core | SHA-256 content hashes | Yes |
| `serde` (+ `derive`) | 1 | MIT OR Apache-2.0 | all crates | Serialization of reports/manifests | Yes |
| `serde_json` | 1 | MIT OR Apache-2.0 | rgs-cli, rgs-app | JSON output; parsing stored unit kinds | Yes |
| `dirs` | 6 | MIT OR Apache-2.0 | rgs-pcsx2, rgs-app | OS default folders (Windows Known Folder "Documents", local app data) | Yes |
| `encoding_rs` | 0.8 | (Apache-2.0 OR MIT) AND BSD-3-Clause (index data) | rgs-pcsx2 | Shift-JIS decoding of save titles in `icon.sys` | Yes. BSD-3-Clause notice must be included in third-party notices |
| `rusqlite` (`bundled`, no default features) | 0.43 | MIT | rgs-core | Local state database (plan §4.3). Requires Rust ≥ 1.89 | Yes |
| SQLite (C library, compiled in via `libsqlite3-sys` `bundled`) | 3.x | Public domain | rgs-core | Database engine | Yes. Compiled with the MSVC/system C compiler at build time |
| `tauri` (default features + `custom-protocol`) | 2 (2.13.0) | Apache-2.0 OR MIT | rgs-gui | Desktop GUI shell (ADR-0004) | Yes. Pulls a large transitive tree, see the generated table |
| `tauri-plugin-dialog` | 2 (2.9.0) | Apache-2.0 OR MIT | rgs-gui | Native file dialog to choose a game image or the PCSX2 program | Yes. Pulls `rfd` 0.18 (MIT), which needs Rust 1.92: rgs-gui declares `rust-version = "1.92"` |
| `tauri-build` | 2 (2.8.0) | Apache-2.0 OR MIT | rgs-gui (build script) | Generates the Tauri context and Windows resources | Yes (build-time only) |
| `rgs-protocol` (RetroGameSync server repository, git, pinned commit) | rev `f35f994b` | AGPL-3.0-or-later (own project) | rgs-remote | Wire types of the server API (ADR-0006) | Yes (same project and license) |
| `ureq` (`native-tls-no-default`, no default features) | 3 (3.6.0) | MIT OR Apache-2.0 | rgs-remote | Blocking HTTPS client for the optional server sync (ADR-0006) | Yes |
| `native-tls` (via `ureq`) | 0.2 | MIT OR Apache-2.0 | rgs-remote | TLS with the operating system's library and trust store: SChannel on Windows, OpenSSL on Linux, Security.framework on macOS | Yes. OpenSSL 3 (Apache-2.0) is a system library on Linux, not shipped |
| `ed25519-dalek` | 2 (2.2.0) | BSD-3-Clause | rgs-remote | Device key pair and challenge signature for server pairing (ADR-0006) | Yes. Notice required in third-party notices |
| `base64` | 0.22 | MIT OR Apache-2.0 | rgs-remote | Encoding of the public key and signatures | Yes |
| `getrandom` | 0.3 | MIT OR Apache-2.0 | rgs-remote | Secure random seed for the device key | Yes |

Test-only dependencies of `rgs-remote` (end-to-end tests, never shipped): `rgs-server` (same git
repository and commit as `rgs-protocol`, AGPL-3.0-or-later, the real server started in-process),
`tokio` 1 (MIT) and `axum` 0.8 (MIT) to run it. Their transitive packages are marked "test only"
below.

System components used by the GUI, not shipped by this project:

| Component | License | Note |
|---|---|---|
| Microsoft Edge WebView2 Runtime (Windows) | Microsoft proprietary terms | Preinstalled on Windows 10/11; used, not redistributed |
| WebKitGTK (Linux), WKWebView (macOS) | LGPL-2.1+ / Apple system framework | Dynamically linked system libraries; not redistributed |

Transitive dependencies (from `Cargo.lock`) are listed in the generated table below.

<!-- transitive:begin -->
Resolved from `Cargo.lock` on 2026-12-07 (`cargo metadata`): 493 third-party packages,
including the Tauri tree of `rgs-gui`. Many are compiled only for some targets (e.g. GTK/WebKitGTK
bindings on Linux, `objc2` crates on macOS, `windows*` on Windows) but are listed because they
appear in the lock file. No package is GPL-incompatible; the only copyleft licenses are MPL-2.0
(file-level) and an LGPL-2.1 option that is not used (MIT/Apache chosen).
26 of them are test-only (the in-process server of the `rgs-remote` end-to-end tests, ADR-0006)
and are marked as such; they are never compiled into a shipped program.

| Crate | Version | License | Compatible / note |
|---|---|---|---|
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | Yes |
| `aho-corasick` | 1.1.5 | Unlicense OR MIT | Yes |
| `alloc-no-stdlib` | 3.0.0 | BSD-3-Clause | Yes. Notice required in third-party notices |
| `alloc-stdlib` | 0.3.0 | BSD-3-Clause | Yes. Notice required in third-party notices |
| `android_system_properties` | 0.1.7 | MIT OR Apache-2.0 | Yes |
| `anyhow` | 1.0.105 | MIT OR Apache-2.0 | Yes |
| `argon2` | 0.5.3 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `async-channel` | 2.5.0 | Apache-2.0 OR MIT | Yes |
| `atk` | 0.19.0 | MIT | Yes |
| `atk-sys` | 0.19.0 | MIT | Yes |
| `atomic-waker` | 1.1.2 | Apache-2.0 OR MIT | Yes |
| `autocfg` | 1.5.1 | Apache-2.0 OR MIT | Yes |
| `axum` | 0.8.9 | MIT | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `axum-core` | 0.5.6 | MIT | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `base64` | 0.21.7 | MIT OR Apache-2.0 | Yes |
| `base64` | 0.22.1 | MIT OR Apache-2.0 | Yes |
| `base64` | 0.23.1 | MIT OR Apache-2.0 | Yes |
| `base64ct` | 1.8.3 | Apache-2.0 OR MIT | Yes |
| `bit-set` | 0.11.1 | Apache-2.0 OR MIT | Yes |
| `bit-vec` | 0.10.2 | Apache-2.0 OR MIT | Yes |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 | Yes |
| `blake2` | 0.10.6 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `block-buffer` | 0.10.4 | MIT OR Apache-2.0 | Yes |
| `block-buffer` | 0.12.1 | MIT OR Apache-2.0 | Yes |
| `block2` | 0.6.2 | MIT | Yes |
| `brotli` | 9.1.5 | BSD-3-Clause AND MIT | Yes. Notice required in third-party notices |
| `brotli-decompressor` | 6.4.2 | BSD-3-Clause/MIT | Yes |
| `bs58` | 0.5.1 | MIT/Apache-2.0 | Yes |
| `bumpalo` | 3.20.4 | MIT OR Apache-2.0 | Yes |
| `bytemuck` | 1.25.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `byteorder` | 1.5.1 | Unlicense OR MIT | Yes |
| `bytes` | 1.12.2 | MIT | Yes |
| `cairo-rs` | 0.22.11 | MIT | Yes |
| `cairo-sys-rs` | 0.22.9 | MIT | Yes |
| `camino` | 1.2.6 | MIT OR Apache-2.0 | Yes |
| `cargo-platform` | 0.3.3 | MIT OR Apache-2.0 | Yes |
| `cargo_metadata` | 0.23.1 | MIT | Yes |
| `cargo_toml` | 1.0.1 | Apache-2.0 OR MIT | Yes |
| `cc` | 1.13.0 | MIT OR Apache-2.0 | Yes |
| `cesu8` | 1.1.0 | Apache-2.0/MIT | Yes |
| `cfb` | 0.14.0 | MIT | Yes |
| `cfg-expr` | 0.20.11 | MIT OR Apache-2.0 | Yes |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | Yes |
| `chrono` | 0.4.45 | MIT OR Apache-2.0 | Yes |
| `combine` | 4.6.9 | MIT | Yes |
| `concurrent-queue` | 2.5.0 | Apache-2.0 OR MIT | Yes |
| `const-oid` | 0.9.6 | Apache-2.0 OR MIT | Yes |
| `const-oid` | 0.10.3 | Apache-2.0 OR MIT | Yes |
| `cookie` | 0.18.3 | MIT OR Apache-2.0 | Yes |
| `core-foundation` | 0.10.1 | MIT OR Apache-2.0 | Yes |
| `core-foundation-sys` | 0.8.7 | MIT OR Apache-2.0 | Yes |
| `core-graphics` | 0.25.0 | MIT OR Apache-2.0 | Yes |
| `core-graphics-types` | 0.2.0 | MIT OR Apache-2.0 | Yes |
| `core_detect` | 1.0.0 | MIT/Apache-2.0 | Yes |
| `cpufeatures` | 0.2.17 | MIT OR Apache-2.0 | Yes |
| `cpufeatures` | 0.3.1 | MIT OR Apache-2.0 | Yes |
| `crc32fast` | 1.5.6 | MIT OR Apache-2.0 | Yes |
| `crossbeam-channel` | 0.5.17 | MIT OR Apache-2.0 | Yes |
| `crossbeam-utils` | 0.8.23 | MIT OR Apache-2.0 | Yes |
| `crypto-common` | 0.1.7 | MIT OR Apache-2.0 | Yes |
| `crypto-common` | 0.2.2 | MIT OR Apache-2.0 | Yes |
| `cssparser` | 0.38.0 | MPL-2.0 | Yes: file-level copyleft (MPL-2.0 §3.3 permits combination with (A)GPL); used unmodified; name in third-party notices |
| `cssparser-macros` | 0.7.1 | MPL-2.0 | Yes: file-level copyleft (MPL-2.0 §3.3 permits combination with (A)GPL); used unmodified; name in third-party notices |
| `ctor` | 1.0.14 | Apache-2.0 OR MIT | Yes |
| `curve25519-dalek` | 4.1.3 | BSD-3-Clause | Yes. Notice required in third-party notices |
| `curve25519-dalek-derive` | 0.1.1 | MIT/Apache-2.0 | Yes |
| `darling` | 0.24.1 | MIT | Yes |
| `darling_core` | 0.24.1 | MIT | Yes |
| `darling_macro` | 0.24.1 | MIT | Yes |
| `dbus` | 0.9.12 | Apache-2.0/MIT | Yes |
| `der` | 0.7.10 | Apache-2.0 OR MIT | Yes |
| `der` | 0.8.3 | Apache-2.0 OR MIT | Yes |
| `deranged` | 0.5.9 | MIT OR Apache-2.0 | Yes |
| `derive_more` | 2.1.1 | MIT | Yes |
| `derive_more-impl` | 2.1.1 | MIT | Yes |
| `digest` | 0.10.7 | MIT OR Apache-2.0 | Yes |
| `digest` | 0.11.3 | MIT OR Apache-2.0 | Yes |
| `dirs` | 6.0.0 | MIT OR Apache-2.0 | Yes |
| `dirs` | 7.0.0 | MIT OR Apache-2.0 | Yes |
| `dirs-sys` | 0.5.0 | MIT OR Apache-2.0 | Yes |
| `dispatch2` | 0.3.1 | Zlib OR Apache-2.0 OR MIT | Yes |
| `displaydoc` | 0.2.7 | MIT OR Apache-2.0 | Yes |
| `dlopen2` | 0.8.2 | MIT | Yes |
| `dlopen2_derive` | 0.4.3 | MIT | Yes |
| `dom_query` | 0.30.0 | MIT | Yes |
| `dpi` | 0.1.2 | Apache-2.0 AND MIT | Yes. Notice required in third-party notices |
| `dtoa` | 1.0.11 | MIT OR Apache-2.0 | Yes |
| `dtoa-short` | 0.3.5 | MPL-2.0 | Yes: file-level copyleft (MPL-2.0 §3.3 permits combination with (A)GPL); used unmodified; name in third-party notices |
| `dunce` | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | Yes |
| `dyn-clone` | 1.0.20 | MIT OR Apache-2.0 | Yes |
| `ed25519` | 2.2.3 | Apache-2.0 OR MIT | Yes |
| `ed25519-dalek` | 2.2.0 | BSD-3-Clause | Yes. Notice required in third-party notices |
| `embed-resource` | 3.0.12 | MIT | Yes |
| `embed_plist` | 1.2.2 | MIT OR Apache-2.0 | Yes |
| `encoding_rs` | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause | Yes. Notice required in third-party notices |
| `equivalent` | 1.0.3 | Apache-2.0 OR MIT | Yes |
| `erased-serde` | 0.4.11 | MIT OR Apache-2.0 | Yes |
| `errno` | 0.3.15 | MIT OR Apache-2.0 | Yes |
| `event-listener` | 5.4.2 | Apache-2.0 OR MIT | Yes |
| `event-listener-strategy` | 0.5.4 | Apache-2.0 OR MIT | Yes |
| `fallible-iterator` | 0.3.0 | MIT/Apache-2.0 | Yes |
| `fallible-streaming-iterator` | 0.1.9 | MIT/Apache-2.0 | Yes |
| `fastrand` | 2.5.0 | Apache-2.0 OR MIT | Yes |
| `fdeflate` | 0.3.7 | MIT OR Apache-2.0 | Yes |
| `fiat-crypto` | 0.2.9 | MIT OR Apache-2.0 OR BSD-1-Clause | Yes |
| `field-offset` | 0.3.6 | MIT OR Apache-2.0 | Yes |
| `filetime` | 0.2.30 | MIT/Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `find-msvc-tools` | 0.1.17 | MIT OR Apache-2.0 | Yes |
| `flate2` | 1.1.11 | MIT OR Apache-2.0 | Yes |
| `fnv` | 1.0.7 | Apache-2.0 / MIT | Yes |
| `foldhash` | 0.2.0 | Zlib | Yes. Notice required in third-party notices |
| `foreign-types` | 0.3.2 | MIT/Apache-2.0 | Yes |
| `foreign-types` | 0.5.0 | MIT/Apache-2.0 | Yes |
| `foreign-types-macros` | 0.2.4 | MIT/Apache-2.0 | Yes |
| `foreign-types-shared` | 0.1.1 | MIT/Apache-2.0 | Yes |
| `foreign-types-shared` | 0.3.1 | MIT/Apache-2.0 | Yes |
| `form_urlencoded` | 1.2.3 | MIT OR Apache-2.0 | Yes |
| `futures-channel` | 0.3.34 | MIT OR Apache-2.0 | Yes |
| `futures-core` | 0.3.34 | MIT OR Apache-2.0 | Yes |
| `futures-executor` | 0.3.34 | MIT OR Apache-2.0 | Yes |
| `futures-io` | 0.3.34 | MIT OR Apache-2.0 | Yes |
| `futures-macro` | 0.3.34 | MIT OR Apache-2.0 | Yes |
| `futures-sink` | 0.3.34 | MIT OR Apache-2.0 | Yes |
| `futures-task` | 0.3.34 | MIT OR Apache-2.0 | Yes |
| `futures-util` | 0.3.34 | MIT OR Apache-2.0 | Yes |
| `gdk` | 0.19.0 | MIT | Yes |
| `gdk-pixbuf` | 0.22.11 | MIT | Yes |
| `gdk-pixbuf-sys` | 0.22.9 | MIT | Yes |
| `gdk-sys` | 0.19.0 | MIT | Yes |
| `gdkwayland-sys` | 0.19.0 | MIT | Yes |
| `gdkx11` | 0.19.0 | MIT | Yes |
| `gdkx11-sys` | 0.19.0 | MIT | Yes |
| `generic-array` | 0.14.7 | MIT | Yes |
| `getrandom` | 0.2.17 | MIT OR Apache-2.0 | Yes |
| `getrandom` | 0.3.4 | MIT OR Apache-2.0 | Yes |
| `getrandom` | 0.4.3 | MIT OR Apache-2.0 | Yes |
| `gio` | 0.22.11 | MIT | Yes |
| `gio-sys` | 0.22.11 | MIT | Yes |
| `glib` | 0.22.11 | MIT | Yes |
| `glib-macros` | 0.22.11 | MIT | Yes |
| `glib-sys` | 0.22.11 | MIT | Yes |
| `glob` | 0.3.4 | MIT OR Apache-2.0 | Yes |
| `gobject-sys` | 0.22.9 | MIT | Yes |
| `gtk` | 0.19.0 | MIT | Yes |
| `gtk-sys` | 0.19.0 | MIT | Yes |
| `gtk3-macros` | 0.19.0 | MIT | Yes |
| `hashbrown` | 0.12.3 | MIT OR Apache-2.0 | Yes |
| `hashbrown` | 0.17.2 | MIT OR Apache-2.0 | Yes |
| `heck` | 0.5.0 | MIT OR Apache-2.0 | Yes |
| `hex` | 0.4.3 | MIT OR Apache-2.0 | Yes |
| `html5ever` | 0.40.1 | MIT OR Apache-2.0 | Yes |
| `http` | 1.6.0 | MIT OR Apache-2.0 | Yes |
| `http-body` | 1.1.0 | MIT | Yes |
| `http-body-util` | 0.1.5 | MIT | Yes |
| `httparse` | 1.10.1 | MIT OR Apache-2.0 | Yes |
| `httpdate` | 1.0.3 | MIT OR Apache-2.0 | Yes |
| `hybrid-array` | 0.4.15 | MIT OR Apache-2.0 | Yes |
| `hyper` | 1.13.0 | MIT | Yes |
| `hyper-util` | 0.1.21 | MIT | Yes |
| `iana-time-zone` | 0.1.65 | MIT OR Apache-2.0 | Yes |
| `iana-time-zone-haiku` | 0.1.2 | MIT OR Apache-2.0 | Yes |
| `ico` | 0.6.0 | MIT | Yes |
| `icu_collections` | 2.4.0 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `icu_locale_core` | 2.4.0 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `icu_normalizer` | 2.4.0 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `icu_normalizer_data` | 2.4.0 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `icu_properties` | 2.4.0 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `icu_properties_data` | 2.4.0 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `icu_provider` | 2.4.0 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `ident_case` | 1.0.1 | MIT/Apache-2.0 | Yes |
| `idna` | 1.1.0 | MIT OR Apache-2.0 | Yes |
| `idna_adapter` | 1.2.2 | Apache-2.0 OR MIT | Yes |
| `indexmap` | 1.9.3 | Apache-2.0 OR MIT | Yes |
| `indexmap` | 2.14.2 | Apache-2.0 OR MIT | Yes |
| `infer` | 0.22.0 | MIT | Yes |
| `ipnet` | 2.12.3 | MIT OR Apache-2.0 | Yes |
| `itoa` | 1.0.19 | MIT OR Apache-2.0 | Yes |
| `javascriptcore-rs` | 2.1.0 | MIT | Yes |
| `javascriptcore-rs-sys` | 2.1.0 | MIT | Yes |
| `jiff` | 0.2.46 | Unlicense OR MIT | Yes |
| `jiff` | 1.1.0 | Unlicense OR MIT | Yes |
| `jiff-core` | 0.1.8 | Unlicense OR MIT | Yes |
| `jiff-core` | 1.1.0 | Unlicense OR MIT | Yes |
| `jiff-static` | 0.2.46 | Unlicense OR MIT | Yes |
| `jiff-static` | 1.1.0 | Unlicense OR MIT | Yes |
| `jiff-tzdb` | 0.1.10 | Unlicense OR MIT | Yes |
| `jiff-tzdb` | 1.0.0 | Unlicense OR MIT | Yes |
| `jiff-tzdb-platform` | 0.1.3 | Unlicense OR MIT | Yes |
| `jiff-tzdb-platform` | 1.0.0 | Unlicense OR MIT | Yes |
| `jni` | 0.21.1 | MIT/Apache-2.0 | Yes |
| `jni-sys` | 0.3.1 | MIT OR Apache-2.0 | Yes |
| `jni-sys` | 0.4.1 | MIT OR Apache-2.0 | Yes |
| `jni-sys-macros` | 0.4.1 | MIT OR Apache-2.0 | Yes |
| `js-sys` | 0.3.107 | MIT OR Apache-2.0 | Yes |
| `json-patch` | 5.0.0 | MIT/Apache-2.0 | Yes |
| `jsonptr` | 0.8.2 | MIT OR Apache-2.0 | Yes |
| `keyboard-types` | 0.8.3 | MIT OR Apache-2.0 | Yes |
| `lazy_static` | 1.5.1 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `libappindicator` | 0.10.0 | Apache-2.0 OR MIT | Yes |
| `libappindicator-sys` | 0.10.0 | Apache-2.0 OR MIT | Yes |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | Yes |
| `libdbus-sys` | 0.2.7 | Apache-2.0/MIT | Yes |
| `libloading` | 0.9.1 | ISC | Yes. Notice required in third-party notices |
| `libredox` | 0.1.25 | MIT | Yes |
| `libsqlite3-sys` | 0.40.0 | MIT | Yes |
| `link-section` | 0.19.4 | Apache-2.0 OR MIT | Yes |
| `linux-raw-sys` | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Yes |
| `litemap` | 0.8.3 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `lock_api` | 0.4.14 | MIT OR Apache-2.0 | Yes |
| `log` | 0.4.35 | MIT OR Apache-2.0 | Yes |
| `markup5ever` | 0.40.0 | MIT OR Apache-2.0 | Yes |
| `matchers` | 0.2.0 | MIT | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `matchit` | 0.8.4 | MIT AND BSD-3-Clause | Yes. Notice required in third-party notices (test only: dev-dependency of rgs-remote, not shipped) |
| `memchr` | 2.8.3 | Unlicense OR MIT | Yes |
| `memoffset` | 0.9.1 | MIT | Yes |
| `mime` | 0.3.18 | MIT OR Apache-2.0 | Yes |
| `miniz_oxide` | 0.8.9 | MIT OR Zlib OR Apache-2.0 | Yes |
| `miniz_oxide` | 0.9.1 | MIT OR Zlib OR Apache-2.0 | Yes |
| `mio` | 1.2.5 | MIT | Yes |
| `muda` | 0.22.2 | Apache-2.0 OR MIT | Yes |
| `multiversion_no_op` | 1.0.0 | Apache-2.0 OR MIT | Yes |
| `native-tls` | 0.2.18 | MIT OR Apache-2.0 | Yes |
| `ndk` | 0.9.0 | MIT OR Apache-2.0 | Yes |
| `ndk-context` | 0.1.1 | MIT OR Apache-2.0 | Yes |
| `ndk-sys` | 0.6.0+11769913 | MIT OR Apache-2.0 | Yes |
| `new_debug_unreachable` | 1.0.6 | MIT | Yes |
| `nu-ansi-term` | 0.50.3 | MIT | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `num-conv` | 0.2.2 | MIT OR Apache-2.0 | Yes |
| `num-traits` | 0.2.19 | MIT OR Apache-2.0 | Yes |
| `num_enum` | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | Yes |
| `num_enum_derive` | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | Yes |
| `objc2` | 0.6.5 | MIT | Yes |
| `objc2-app-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-cloud-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-core-data` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-core-foundation` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-core-graphics` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-core-image` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-core-location` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-core-text` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-encode` | 4.1.0 | MIT | Yes |
| `objc2-exception-helper` | 0.1.1 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-foundation` | 0.3.2 | MIT | Yes |
| `objc2-io-surface` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-quartz-core` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-ui-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-uniform-type-identifiers` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-user-notifications` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `objc2-web-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Yes |
| `once_cell` | 1.21.4 | MIT OR Apache-2.0 | Yes |
| `openssl` | 0.10.82 | Apache-2.0 | Yes |
| `openssl-macros` | 0.1.1 | MIT/Apache-2.0 | Yes |
| `openssl-probe` | 0.2.2 | MIT OR Apache-2.0 | Yes |
| `openssl-sys` | 0.9.118 | MIT | Yes |
| `option-ext` | 0.2.0 | MPL-2.0 | Yes: file-level copyleft (MPL-2.0 §3.3 permits combination with (A)GPL); used unmodified; name in third-party notices |
| `pango` | 0.22.9 | MIT | Yes |
| `pango-sys` | 0.22.11 | MIT | Yes |
| `parking` | 2.2.1 | Apache-2.0 OR MIT | Yes |
| `parking_lot` | 0.12.5 | MIT OR Apache-2.0 | Yes |
| `parking_lot_core` | 0.9.12 | MIT OR Apache-2.0 | Yes |
| `password-hash` | 0.5.0 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `pem-rfc7468` | 1.0.0 | Apache-2.0 OR MIT | Yes |
| `percent-encoding` | 2.3.2 | MIT OR Apache-2.0 | Yes |
| `phf` | 0.14.0 | MIT | Yes |
| `phf_codegen` | 0.14.0 | MIT | Yes |
| `phf_generator` | 0.14.0 | MIT | Yes |
| `phf_macros` | 0.14.0 | MIT | Yes |
| `phf_shared` | 0.14.0 | MIT | Yes |
| `pin-project-lite` | 0.2.19 | Apache-2.0 OR MIT | Yes |
| `pkcs8` | 0.10.2 | Apache-2.0 OR MIT | Yes |
| `pkg-config` | 0.3.34 | MIT OR Apache-2.0 | Yes |
| `plist` | 1.10.5 | MIT | Yes |
| `png` | 0.18.1 | MIT OR Apache-2.0 | Yes |
| `portable-atomic` | 1.15.0 | Apache-2.0 OR MIT | Yes |
| `portable-atomic-util` | 0.2.8 | Apache-2.0 OR MIT | Yes |
| `potential_utf` | 0.1.6 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `powerfmt` | 0.2.1 | MIT OR Apache-2.0 | Yes |
| `precomputed-hash` | 0.1.1 | MIT | Yes |
| `proc-macro-crate` | 3.5.0 | MIT OR Apache-2.0 | Yes |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | Yes |
| `quick-xml` | 0.42.0 | MIT | Yes |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | Yes |
| `r-efi` | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | Yes (used under MIT/Apache option) |
| `r-efi` | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | Yes (used under MIT/Apache option) |
| `rand_core` | 0.6.4 | MIT OR Apache-2.0 | Yes |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib | Yes |
| `redox_syscall` | 0.5.18 | MIT | Yes |
| `redox_users` | 0.5.3 | MIT | Yes |
| `ref-cast` | 1.0.27 | MIT OR Apache-2.0 | Yes |
| `ref-cast-impl` | 1.0.27 | MIT OR Apache-2.0 | Yes |
| `regex` | 1.13.2 | MIT OR Apache-2.0 | Yes |
| `regex-automata` | 0.4.19 | MIT OR Apache-2.0 | Yes |
| `regex-syntax` | 0.8.12 | MIT OR Apache-2.0 | Yes |
| `reqwest` | 0.13.5 | MIT OR Apache-2.0 | Yes |
| `rfd` | 0.18.0 | MIT | Yes |
| `rusqlite` | 0.43.0 | MIT | Yes |
| `rustc-hash` | 2.1.4 | Apache-2.0 OR MIT | Yes |
| `rustc_version` | 0.4.1 | MIT OR Apache-2.0 | Yes |
| `rustix` | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Yes |
| `rustls-pki-types` | 1.16.0 | MIT OR Apache-2.0 | Yes |
| `rustversion` | 1.0.23 | MIT OR Apache-2.0 | Yes |
| `ryu` | 1.0.23 | Apache-2.0 OR BSL-1.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `same-file` | 1.0.6 | Unlicense/MIT | Yes |
| `schannel` | 0.1.30 | MIT | Yes |
| `schemars` | 0.8.22 | MIT | Yes |
| `schemars` | 0.9.0 | MIT | Yes |
| `schemars` | 1.2.3 | MIT | Yes |
| `schemars_derive` | 0.8.22 | MIT | Yes |
| `scopeguard` | 1.2.0 | MIT OR Apache-2.0 | Yes |
| `security-framework` | 3.7.0 | MIT OR Apache-2.0 | Yes |
| `security-framework-sys` | 2.17.0 | MIT OR Apache-2.0 | Yes |
| `selectors` | 0.41.0 | MPL-2.0 | Yes: file-level copyleft (MPL-2.0 §3.3 permits combination with (A)GPL); used unmodified; name in third-party notices |
| `semver` | 1.0.28 | MIT OR Apache-2.0 | Yes |
| `serde` | 1.0.229 | MIT OR Apache-2.0 | Yes |
| `serde-untagged` | 0.1.9 | MIT OR Apache-2.0 | Yes |
| `serde_core` | 1.0.229 | MIT OR Apache-2.0 | Yes |
| `serde_derive` | 1.0.229 | MIT OR Apache-2.0 | Yes |
| `serde_derive_internals` | 0.29.1 | MIT OR Apache-2.0 | Yes |
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | Yes |
| `serde_path_to_error` | 0.1.20 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `serde_repr` | 0.1.21 | MIT OR Apache-2.0 | Yes |
| `serde_spanned` | 0.6.9 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `serde_spanned` | 1.1.3 | MIT OR Apache-2.0 | Yes |
| `serde_urlencoded` | 0.7.1 | MIT/Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `serde_with` | 3.25.0 | MIT OR Apache-2.0 | Yes |
| `serde_with_macros` | 3.25.0 | MIT OR Apache-2.0 | Yes |
| `serialize-to-javascript` | 0.1.2 | MIT OR Apache-2.0 | Yes |
| `serialize-to-javascript-impl` | 0.1.2 | MIT OR Apache-2.0 | Yes |
| `servo_arc` | 0.5.0 | MIT OR Apache-2.0 | Yes |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 | Yes |
| `sha2` | 0.11.3 | MIT OR Apache-2.0 | Yes |
| `sharded-slab` | 0.1.7 | MIT | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 | Yes |
| `signal-hook-registry` | 1.4.9 | MIT OR Apache-2.0 | Yes |
| `signature` | 2.2.0 | Apache-2.0 OR MIT | Yes |
| `simd-adler32` | 0.3.10 | MIT | Yes |
| `simdutf8` | 0.1.5 | MIT OR Apache-2.0 | Yes |
| `siphasher` | 1.0.4 | MIT OR Apache-2.0 | Yes |
| `slab` | 0.4.12 | MIT | Yes |
| `smallvec` | 1.16.6 | MIT OR Apache-2.0 | Yes |
| `socket2` | 0.6.5 | MIT OR Apache-2.0 | Yes |
| `softbuffer` | 0.4.8 | MIT OR Apache-2.0 | Yes |
| `soup3` | 0.9.0 | MIT | Yes |
| `soup3-sys` | 0.9.0 | MIT | Yes |
| `spki` | 0.7.3 | Apache-2.0 OR MIT | Yes |
| `stable_deref_trait` | 1.2.1 | MIT OR Apache-2.0 | Yes |
| `static_vcruntime` | 3.0.0 | MIT OR Apache-2.0 OR Zlib | Yes |
| `string_cache` | 0.11.0 | MIT OR Apache-2.0 | Yes |
| `string_cache_codegen` | 0.11.2 | MIT OR Apache-2.0 | Yes |
| `strsim` | 0.11.1 | MIT | Yes |
| `subtle` | 2.6.1 | BSD-3-Clause | Yes. Notice required in third-party notices |
| `swift-rs` | 1.0.9 | MIT OR Apache-2.0 | Yes |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | Yes |
| `syn` | 3.0.10 | MIT OR Apache-2.0 | Yes |
| `sync_wrapper` | 1.0.3 | Apache-2.0 | Yes. Notice required in third-party notices |
| `synstructure` | 0.14.0 | MIT | Yes |
| `system-deps` | 7.0.8 | MIT OR Apache-2.0 | Yes |
| `system-deps` | 9.0.1 | MIT OR Apache-2.0 | Yes |
| `tao` | 0.38.0 | Apache-2.0 | Yes. Notice required in third-party notices |
| `tao-macros` | 0.1.4 | MIT OR Apache-2.0 | Yes |
| `tar` | 0.4.46 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `target-lexicon` | 0.13.5 | Apache-2.0 WITH LLVM-exception | Yes. Notice required in third-party notices |
| `tauri` | 2.13.0 | Apache-2.0 OR MIT | Yes |
| `tauri-build` | 2.8.0 | Apache-2.0 OR MIT | Yes |
| `tauri-codegen` | 2.8.0 | Apache-2.0 OR MIT | Yes |
| `tauri-macros` | 2.8.0 | Apache-2.0 OR MIT | Yes |
| `tauri-plugin` | 2.8.0 | Apache-2.0 OR MIT | Yes |
| `tauri-plugin-dialog` | 2.9.0 | Apache-2.0 OR MIT | Yes |
| `tauri-plugin-fs` | 2.8.0 | Apache-2.0 OR MIT | Yes |
| `tauri-runtime` | 2.13.0 | Apache-2.0 OR MIT | Yes |
| `tauri-runtime-wry` | 2.13.0 | Apache-2.0 OR MIT | Yes |
| `tauri-utils` | 2.11.0 | Apache-2.0 OR MIT | Yes |
| `tauri-winres` | 0.3.7 | MIT | Yes |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | Yes |
| `tendril` | 0.5.1 | MIT OR Apache-2.0 | Yes |
| `thiserror` | 1.0.69 | MIT OR Apache-2.0 | Yes |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | Yes |
| `thiserror-impl` | 1.0.69 | MIT OR Apache-2.0 | Yes |
| `thiserror-impl` | 2.0.21 | MIT OR Apache-2.0 | Yes |
| `thread_local` | 1.1.10 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `time` | 0.3.55 | MIT OR Apache-2.0 | Yes |
| `time-core` | 0.1.9 | MIT OR Apache-2.0 | Yes |
| `time-macros` | 0.2.32 | MIT OR Apache-2.0 | Yes |
| `tinystr` | 0.8.5 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `tinyvec` | 1.13.3 | Zlib OR Apache-2.0 OR MIT | Yes |
| `tokio` | 1.54.1 | MIT | Yes |
| `tokio-macros` | 2.7.2 | MIT | Yes |
| `tokio-util` | 0.7.20 | MIT | Yes |
| `toml` | 0.8.23 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `toml` | 1.2.3+spec-1.1.0 | MIT OR Apache-2.0 | Yes |
| `toml_datetime` | 0.6.11 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `toml_datetime` | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | Yes |
| `toml_edit` | 0.22.27 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `toml_edit` | 0.25.21+spec-1.1.0 | MIT OR Apache-2.0 | Yes |
| `toml_parser` | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 | Yes |
| `toml_write` | 0.1.2 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `toml_writer` | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | Yes |
| `tower` | 0.5.3 | MIT | Yes |
| `tower-http` | 0.6.11 | MIT | Yes |
| `tower-layer` | 0.3.3 | MIT | Yes |
| `tower-service` | 0.3.3 | MIT | Yes |
| `tracing` | 0.1.44 | MIT | Yes |
| `tracing-attributes` | 0.1.31 | MIT | Yes |
| `tracing-core` | 0.1.36 | MIT | Yes |
| `tracing-log` | 0.2.0 | MIT | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `tracing-serde` | 0.2.0 | MIT | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `tracing-subscriber` | 0.3.23 | MIT | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `tray-icon` | 0.27.0 | MIT OR Apache-2.0 | Yes |
| `try-lock` | 0.2.5 | MIT | Yes |
| `typeid` | 1.0.3 | MIT OR Apache-2.0 | Yes |
| `typenum` | 1.20.1 | MIT OR Apache-2.0 | Yes |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | Yes. Notice required in third-party notices |
| `unicode-segmentation` | 1.13.3 | MIT OR Apache-2.0 | Yes |
| `ureq` | 3.6.0 | MIT OR Apache-2.0 | Yes |
| `ureq-proto` | 0.7.2 | MIT OR Apache-2.0 | Yes |
| `url` | 2.5.9 | MIT OR Apache-2.0 | Yes |
| `urlpattern` | 0.6.0 | MIT | Yes |
| `utf8-zero` | 0.8.1 | MIT OR Apache-2.0 | Yes |
| `utf8_iter` | 1.1.0 | Apache-2.0 OR MIT | Yes |
| `utf_types` | 1.0.0 | Apache-2.0 OR MIT | Yes |
| `uuid` | 1.29.3 | Apache-2.0 OR MIT | Yes |
| `valuable` | 0.1.1 | MIT | Yes |
| `vcpkg` | 0.2.15 | MIT/Apache-2.0 | Yes |
| `version-compare` | 0.2.1 | MIT | Yes |
| `version_check` | 0.9.5 | MIT/Apache-2.0 | Yes |
| `vswhom` | 0.1.0 | MIT | Yes |
| `vswhom-sys` | 0.1.3 | MIT | Yes |
| `walkdir` | 2.5.1 | Unlicense/MIT | Yes |
| `want` | 0.3.2 | MIT | Yes |
| `wasi` | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Yes |
| `wasip2` | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Yes |
| `wasm-bindgen` | 0.2.130 | MIT OR Apache-2.0 | Yes |
| `wasm-bindgen-futures` | 0.4.80 | MIT OR Apache-2.0 | Yes |
| `wasm-bindgen-macro` | 0.2.130 | MIT OR Apache-2.0 | Yes |
| `wasm-bindgen-macro-support` | 0.2.130 | MIT OR Apache-2.0 | Yes |
| `wasm-bindgen-shared` | 0.2.130 | MIT OR Apache-2.0 | Yes |
| `wasm-streams` | 0.5.0 | MIT OR Apache-2.0 | Yes |
| `web-sys` | 0.3.107 | MIT OR Apache-2.0 | Yes |
| `web-time` | 1.1.0 | MIT OR Apache-2.0 | Yes |
| `web_atoms` | 0.3.0 | MIT OR Apache-2.0 | Yes |
| `webkit2gtk` | 3.1.0 | MIT | Yes |
| `webkit2gtk-sys` | 3.1.0 | MIT | Yes |
| `webview2-com` | 0.39.1 | MIT | Yes |
| `webview2-com-macros` | 0.8.1 | MIT | Yes |
| `webview2-com-sys` | 0.39.1 | MIT | Yes |
| `winapi` | 0.3.9 | MIT/Apache-2.0 | Yes |
| `winapi-i686-pc-windows-gnu` | 0.4.0 | MIT/Apache-2.0 | Yes |
| `winapi-util` | 0.1.11 | Unlicense OR MIT | Yes |
| `winapi-x86_64-pc-windows-gnu` | 0.4.0 | MIT/Apache-2.0 | Yes |
| `window-vibrancy` | 0.8.1 | Apache-2.0 OR MIT | Yes |
| `windows` | 0.62.2 | MIT OR Apache-2.0 | Yes |
| `windows-collections` | 0.3.2 | MIT OR Apache-2.0 | Yes |
| `windows-core` | 0.62.2 | MIT OR Apache-2.0 | Yes |
| `windows-future` | 0.3.2 | MIT OR Apache-2.0 | Yes |
| `windows-implement` | 0.60.2 | MIT OR Apache-2.0 | Yes |
| `windows-interface` | 0.59.3 | MIT OR Apache-2.0 | Yes |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 | Yes |
| `windows-link` | 0.101.0 | MIT OR Apache-2.0 | Yes |
| `windows-numerics` | 0.3.1 | MIT OR Apache-2.0 | Yes |
| `windows-result` | 0.4.1 | MIT OR Apache-2.0 | Yes |
| `windows-strings` | 0.5.1 | MIT OR Apache-2.0 | Yes |
| `windows-sys` | 0.45.0 | MIT OR Apache-2.0 | Yes |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | Yes |
| `windows-sys` | 0.101.0 | MIT OR Apache-2.0 | Yes |
| `windows-targets` | 0.42.2 | MIT OR Apache-2.0 | Yes |
| `windows-threading` | 0.2.1 | MIT OR Apache-2.0 | Yes |
| `windows-version` | 0.1.7 | MIT OR Apache-2.0 | Yes |
| `windows_aarch64_gnullvm` | 0.42.2 | MIT OR Apache-2.0 | Yes |
| `windows_aarch64_msvc` | 0.42.2 | MIT OR Apache-2.0 | Yes |
| `windows_i686_gnu` | 0.42.2 | MIT OR Apache-2.0 | Yes |
| `windows_i686_msvc` | 0.42.2 | MIT OR Apache-2.0 | Yes |
| `windows_x86_64_gnu` | 0.42.2 | MIT OR Apache-2.0 | Yes |
| `windows_x86_64_gnullvm` | 0.42.2 | MIT OR Apache-2.0 | Yes |
| `windows_x86_64_msvc` | 0.42.2 | MIT OR Apache-2.0 | Yes |
| `winnow` | 0.7.15 | MIT | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `winnow` | 1.0.5 | MIT | Yes |
| `winreg` | 0.56.0 | MIT | Yes |
| `wit-bindgen` | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Yes |
| `writeable` | 0.6.4 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `wry` | 0.58.2 | Apache-2.0 OR MIT | Yes |
| `x11` | 2.21.0 | MIT | Yes |
| `x11-dl` | 2.21.0 | MIT | Yes |
| `xattr` | 1.7.0 | MIT OR Apache-2.0 | Yes (test only: dev-dependency of rgs-remote, not shipped) |
| `yoke` | 0.8.4 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `yoke-derive` | 0.8.4 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `zerofrom` | 0.1.8 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `zerofrom-derive` | 0.1.8 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `zeroize` | 1.9.2 | Apache-2.0 OR MIT | Yes |
| `zerotrie` | 0.2.5 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `zerovec` | 0.11.9 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `zerovec-derive` | 0.11.7 | Unicode-3.0 | Yes. Notice required in third-party notices |
| `zlib-rs` | 0.6.9 | Zlib | Yes. Notice required in third-party notices |
| `zmij` | 1.0.23 | MIT | Yes |
<!-- transitive:end -->

## Development tools (not redistributed)

| Tool | Version | License | Use | Compatible / note |
|---|---|---|---|---|
| Rust toolchain (rustc, cargo, std) via rustup | rustup 1.29.3, rustc 1.100.1 | MIT OR Apache-2.0 | Compiler and build | Yes. `std` is linked into binaries under MIT/Apache-2.0 |
| Visual Studio Build Tools 2026 (MSVC linker, Windows SDK) | 18.x | Microsoft proprietary license terms | Windows linker (ADR-0002) | Dev-only, not redistributed. Not required for Linux/macOS builds |
| Windows PowerShell 5.1 | OS component | Microsoft | Phase 0 harness | Dev/test only |
| git | system install | GPL-2.0-only | Version control | Tool only, not linked |
| Tauri CLI (`cargo-tauri`, crate `tauri-cli`) | 2.13.0 | Apache-2.0 OR MIT | Builds the Windows installer (ADR-0005) | Build tool, not shipped. Installed 2026-12-06 with the owner's approval (`cargo install tauri-cli --version "^2" --locked`) |
| NSIS (downloaded by the Tauri CLI from `tauri-apps/binary-releases`) and `nsis_tauri_utils` plugin | NSIS 3.13, nsis_tauri_utils 0.6.1 | NSIS: zlib/libpng (some parts bzip2, CPL); plugin: Apache-2.0 OR MIT | Installer compiler | The generated installer contains the NSIS runtime stub (zlib/libpng license, compatible). Downloaded by the Tauri CLI (hash-checked) on 2026-12-06 |

## CI services and actions (GitHub Actions, not redistributed)

Workflows in `.github/workflows/` (`ci.yml`, `windows-installer.yml`). They run on GitHub-hosted
runners once the repository is on GitHub; nothing in the app connects to these services.

| Action | Version (tag) | License | Use | Note |
|---|---|---|---|---|
| `actions/checkout` | v5 | MIT | Check out the repository | Pin to a commit SHA before the repository is public |
| `actions/upload-artifact` | v4 | MIT | Keep the built installer and its checksum | Same |
| `actions/download-artifact` | v4 | MIT | Hand the installer to the draft-release job (`v*` tags) | Same |
| `dtolnay/rust-toolchain` | `stable`, `1.89` | MIT OR Apache-2.0 | Install Rust (MSRV job uses 1.89) | Same |

The installer workflow also installs the Tauri CLI and lets it download NSIS (see Development
tools). Its draft-release job uses the GitHub CLI (`gh`, MIT) preinstalled on the runner; it is
the only job with write access to the repository contents and runs no project code. No caching action is used yet; adding one means registering it here first.
## Reference material (read, not copied)

| Item | License | Use |
|---|---|---|
| PCSX2 source (`../PCSX2`) | GPL-3.0-or-later (mostly; see AP §10) | Format and behaviour analysis. No code copied |
| PCSX2 2.8.2 binary | GPL-3.0-or-later | Runtime validation target (Phase 0) |
| `GameIndex.yaml` (PCSX2) | Repository license (GPL), presumed | Possible runtime lookup from the user's install. Not bundled |

## Project texts

| Item | Source | License / note |
|---|---|---|
| `LICENSE` (AGPL-3.0 full text) | https://www.gnu.org/licenses/agpl-3.0.txt, fetched 2026-12-05, SHA-256 `0d96a4ff68ad6d4b6f1f30f713b18d5184912ba8dd389f86aa7710db079abcb0` | Verbatim copying permitted by the FSF; unmodified |
| Contributor Covenant 2.1 | Adopted by reference in `CODE_OF_CONDUCT.md` (not copied) | CC BY 4.0 |
| Logo and app icon (`assets/branding/retrogamesync-banner.png`, `retrogamesync-icon.png`) | Provided by the project owner, 2026-12-06. App icons in `crates/rgs-gui/icons/` and `ui/assets/app-icon.png` are generated from the icon with `cargo tauri icon` | License not yet stated (open decision for the owner; the AGPL covers the code, a logo is usually licensed separately, e.g. as a trademark) |

## Test data

| Item | Source | License / note |
|---|---|---|
| PS2 BIOS | User's own console dump | Proprietary (Sony). Never committed, uploaded or logged |
| Test game / homebrew | TBD | To be checked before use |

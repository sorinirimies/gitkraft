# Development and macOS CI

Run `just check-all` for the local quality gate and `nu scripts/tests/run_all.nu` for the Nushell tests.

GitHub CI's `test-darling` cross-compiles the default-feature tests for `gitkraft-settings`,
`gitkraft-platforms`, and `gitkraft-ci` to `x86_64-apple-darwin` with cargo-zigbuild, then
runs the binaries single-threaded under [Darling](https://github.com/darlinghq/darling) on
Ubuntu 24.04. The build looks for macOS frameworks in Darling's installed framework directory;
`gitkraft-settings` needs CoreFoundation through Chrono's time-zone support. `gitkraft-core`,
`gitkraft-hub`, and `gitkraft-mcp` pull in git2's vendored
OpenSSL, whose Darwin build needs CommonCrypto headers unavailable to Zig on Linux. The iced
GUI (`gitkraft`) requires AppKit and Metal, which Darling does not support. The TUI and web
front ends also activate desktop notification dependencies and depend on core. These crates
are excluded from this headless job; native macOS CI still covers them. The platform crate's
desktop feature is not tested here. Known Darling-only gaps, if any, are listed with reasons
in `scripts/ci/darling_skip.toml`; results, build errors and runner diagnostics are uploaded
as `darling-trial-results`, even on failure.

This is not native macOS: Darling emulates kernel services and runs Intel binaries on a
case-sensitive Linux filesystem. It does not cover Apple Silicon, macOS filesystem behavior,
GUI, signing or DMG packaging. The independent native `macos.yml` nightly and manual run
remain essential. Release workflows continue using real Macs. Darling requires Ubuntu 24.04,
unprivileged user namespaces and overlayfs; the job resets the AppArmor namespace restriction
on its ephemeral runner.

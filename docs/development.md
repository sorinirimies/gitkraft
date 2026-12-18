# Development and macOS CI

Run `just check-all` for the local quality gate and `nu scripts/tests/run_all.nu` for the Nushell tests.

GitHub CI's `test-darling` cross-compiles the default-feature tests for `gitkraft-settings`
to `x86_64-apple-darwin` with cargo-zigbuild, then
runs the binaries single-threaded under [Darling](https://github.com/darlinghq/darling) on
Ubuntu 24.04. The job downloads the macOS 11.3 SDK from `joseluisq/macosx-sdks`, verifies
its pinned SHA-256, and uses its framework link stubs: `gitkraft-settings` needs CoreFoundation
through Chrono's time-zone support. Linking directly against Darling's frameworks caused Zig's
linker to crash. `gitkraft-platforms` and `gitkraft-ci` also link Security via reqwest; Zig
0.14.1 segfaulted while linking them even with SDK stubs. `gitkraft-core`, `gitkraft-hub`, and
`gitkraft-mcp` pull in git2's vendored OpenSSL; their Linux-to-Darwin cross-build is not yet
verified with the SDK. The iced
GUI (`gitkraft`) requires AppKit and Metal, which Darling does not support. The TUI and web
front ends also activate desktop notification dependencies and depend on core. These crates
are excluded from this headless job; native macOS CI still covers them. The platform crate's
desktop feature is not tested here. Sixteen settings tests involving temporary files or
persistence exit the process under Darling with no diagnostic; isolated probes confirmed each.
They are listed in `scripts/ci/darling_skip.toml` and remain enabled on native macOS. Results,
build errors and runner diagnostics are uploaded as `darling-trial-results`, even on failure.

This is not native macOS: Darling emulates kernel services and runs Intel binaries on a
case-sensitive Linux filesystem. It does not cover Apple Silicon, macOS filesystem behavior,
GUI, signing or DMG packaging. The independent native `macos.yml` nightly and manual run
remain essential. Release workflows continue using real Macs. Darling requires Ubuntu 24.04,
unprivileged user namespaces and overlayfs; the job resets the AppArmor namespace restriction
on its ephemeral runner.

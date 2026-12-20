#!/usr/bin/env nu
# Runs the macOS (x86_64-apple-darwin) Rust test binaries under Darling (https://github.com/darlinghq/darling)
# on a Linux x86_64 runner, to cut macOS-runner queue time. The binaries are cross-compiled with
# cargo-zigbuild, so no Mac is needed.
#
#   nu scripts/ci/darling_tests.nu install [--tag <tag>]                 installs Darling from its GitHub release
#   nu scripts/ci/darling_tests.nu build [--target <t>] [--package <p>]  cross-compiles test binaries (cargo zigbuild --tests), prints their paths
#   nu scripts/ci/darling_tests.nu run <exe>... [--allow-fail]           runs each under Darling, prints a summary
#
# Darling mounts the host filesystem under /Volumes/SystemRoot; `darling <abs path>` runs a binary.
# --allow-fail is the trial mode: the table is printed but the exit code is always 0.

# Verify downloaded SDK before extraction; do not trust a moving release asset.
export def verify_sha256 [file: path, expected: string] {
    let actual = open --raw $file | hash sha256
    if $actual != $expected { error make --unspanned { msg: $"SDK SHA-256 mismatch: ($actual)" } }
}

# The test executables cargo reports for a --message-format=json run: compiler-artifact
# messages of the test profile with an executable. Deduplicated and sorted.
export def test_executables [lines: list<string>]: nothing -> list<string> {
    $lines
    | where {|l| $l starts-with "{" }
    | each {|l| $l | from json }
    | where {|m| ($m.reason? == "compiler-artifact") and ($m.profile?.test? | default false) and ($m.executable? != null) }
    | get executable
    | uniq
    | sort
}

# Cargo emits rendered rustc diagnostics on JSON stdout, not stderr.
export def compiler_diagnostics [lines: list<string>]: nothing -> list<string> {
    $lines
    | where {|l| $l starts-with "{" }
    | each {|l| $l | from json }
    | where {|m| $m.reason? == "compiler-message" and $m.message?.rendered? != null }
    | get message.rendered
}

# Libtest lists one test per line, followed by ': test'.
export def listed_tests [output: string]: nothing -> list<string> {
    $output | lines | where {|line| $line | str ends-with ': test' } | each {|line| $line | str replace -r ': test$' '' }
}

# Counts the results ({ exe, code }) that passed (code 0) and failed.
export def summarize [results: list]: nothing -> record<passed: int, failed: int> {
    let passed = $results | where code == 0 | length
    { passed: $passed, failed: (($results | length) - $passed) }
}

def "main install" [--tag: string = "latest"] {
    let dir = mktemp --directory
    if $tag == "latest" {
        ^gh release download -R darlinghq/darling --pattern 'debs_*.zip' --dir $dir
    } else {
        ^gh release download $tag -R darlinghq/darling --pattern 'debs_*.zip' --dir $dir
    }
    let zip = glob $"($dir)/debs_*.zip"
    if ($zip | is-empty) {
        error make --unspanned { msg: $"no debs_*.zip asset found in the Darling release ($tag)" }
    }
    ^unzip -o $zip.0 -d $dir
    let debs = glob $"($dir)/**/*.deb"
    if ($debs | is-empty) {
        error make --unspanned { msg: "no .deb files found in the Darling release asset" }
    }
    # The debs are built for Ubuntu noble (24.04): run on ubuntu-24.04, install all together (metapackages depend on each other).
    ^sudo apt-get update
    ^sudo apt-get install -y ...$debs
    let v = ^darling --version | complete
    if $v.exit_code != 0 {
        error make --unspanned { msg: $"darling is not usable after install: ($v.stderr | str trim)" }
    }
    print ($v.stdout | str trim)
}

# Zig needs framework link stubs; Darling's Mach-O frameworks crash Zig's linker.
def "main install-sdk" [--dir: path = ".darling-sdk"] {
    let dir = $dir | path expand
    mkdir $dir
    let archive = $dir | path join MacOSX11.3.sdk.tar.xz
    ^gh release download 11.3 -R joseluisq/macosx-sdks --pattern MacOSX11.3.sdk.tar.xz --dir $dir --clobber
    verify_sha256 $archive 9adc1373d3879e1973d28ad9f17c9051b02931674a3ec2a2498128989ece2cb1
    ^tar -xf $archive -C $dir
    rm $archive
    if not (($dir | path join MacOSX11.3.sdk System Library Frameworks CoreFoundation.framework CoreFoundation.tbd) | path exists) {
        error make --unspanned { msg: "SDK is missing CoreFoundation link stub" }
    }
}

def "main build" [--target: string = "x86_64-apple-darwin", --package: string = ""] {
    let scope = if ($package | is-empty) {
        # Core, hub and MCP pull git2/vendored OpenSSL, whose Darwin build initially
        # lacked CommonCrypto headers. Platforms and CI link Security via reqwest;
        # Zig 0.14.1 segfaults linking them even with SDK stubs. GUI needs AppKit/
        # Metal; TUI and web enable desktop. Native macOS CI still tests all crates.
        [-p gitkraft-settings]
    } else {
        ["-p" $package]
    }
    let r = ^cargo zigbuild --target $target --tests --message-format=json ...$scope | complete
    if $r.exit_code != 0 {
        compiler_diagnostics ($r.stdout | lines) | each {|d| print -e $d }
        print -e $r.stderr
        error make --unspanned { msg: $"cargo zigbuild failed with exit code ($r.exit_code)" }
    }
    test_executables ($r.stdout | lines) | each {|e| print $e }
    null
}

# Cargo embeds absolute workspace paths in CARGO_BIN_EXE_*. Create the mapping
# through the guest mount: modifying the overlay upperdir from Linux while it
# is mounted can leave the new symlink invisible to the guest.
export def workspace_smoke_args [workspace: string, mounted_workspace: string]: nothing -> list<string> {
    let script = r#'workspace=$1
mounted_workspace=$2
if [ -e "$workspace" ] && [ ! -L "$workspace" ]; then
    echo "cannot map workspace over existing guest path: $workspace" >&2
    exit 1
fi
mkdir -p "$(dirname "$workspace")"
ln -sfn "$mounted_workspace" "$workspace"
if [ ! -r "$workspace/Cargo.toml" ]; then
    echo "workspace mapping is not readable: $workspace" >&2
    exit 1
fi
uname -a'#
    [shell /bin/sh -eu -c $script sh $workspace $mounted_workspace]
}

# Keep both output streams, including failures, for the always-uploaded artifact.
def "main build-to-file" [--dir: path = "darling-trial", --target: string = "x86_64-apple-darwin", --package: string = ""] {
    mkdir $dir
    let args = if ($package | is-empty) { [] } else { [--package $package] }
    # Call the same script so that build errors can be captured without losing their exit code.
    let r = if ($package | is-empty) {
        ^nu $env.CURRENT_FILE build --target $target | complete
    } else {
        ^nu $env.CURRENT_FILE build --target $target ...$args | complete
    }
    $r.stdout | save -f ($dir | path join executables.txt)
    $r.stderr | save -f ($dir | path join build-errors.log)
    if $r.exit_code != 0 {
        print -e $r.stderr
        error make --unspanned { msg: $"cross-compilation failed with exit code ($r.exit_code)" }
    }
    if ($r.stdout | str trim | is-empty) {
        error make --unspanned { msg: "cross-compilation produced no test executables" }
    }
}

# Redirect every fd before starting darlingserver, which otherwise holds pipes open.
def "main smoke" [--dir: path = "darling-trial"] {
    mkdir $dir
    let log = $dir | path join smoke.log | path expand
    let workspace = $env.PWD
    let args = workspace_smoke_args $workspace $"/Volumes/SystemRoot($workspace)"
    let r = ^bash -c 'log=$1; shift; exec timeout --kill-after=10 90 darling "$@" </dev/null >"$log" 2>&1' bash $log ...$args | complete
    print (open --raw $log)
    if $r.exit_code != 0 { error make --unspanned { msg: $"Darling smoke test failed: ($r.exit_code)" } }
}

# Stream the test run into the artifact and retain the child's failing status.
def "main run-list" [--dir: path = "darling-trial"] {
    let list = $dir | path join executables.txt
    let executables = open --raw $list | lines | where {|line| ($line | str trim) != "" }
    if ($executables | is-empty) { error make --unspanned { msg: "no test executables in list" } }
    let log = $dir | path join results.log
    ^nu $env.CURRENT_FILE run ...$executables o+e>| tee { save -f $log }
}

def "main shutdown" [] {
    # Suppress the daemon's inherited fds and tolerate setup failing before install.
    ^bash -c 'darling shutdown </dev/null >/dev/null 2>&1 || true'
}

def "main diagnostics" [--dir: path = "darling-trial"] {
    mkdir $dir
    let log = $dir | path join diagnostics.log
    ^bash -c 'uname -smr; sysctl kernel.apparmor_restrict_unprivileged_userns || true; grep -w overlay /proc/filesystems || echo "overlayfs not listed in /proc/filesystems"' o+e>| tee { save -f $log }
}

# libtest `--skip` args for the tests Darling cannot run (scripts/ci/darling_skip.toml).
export def skip_args [file: path]: nothing -> list<string> {
    if not ($file | path exists) { return [] }
    (open $file).skip? | default [] | each {|s| ["--skip" $s.test] } | flatten
}

# True when `exe` is a whole binary listed under [[skip_binary]] (name, hash stripped).
# Cargo puts executables in target/.../deps, so crate directories are not available here.
export def binary_skipped [exe: string, file: path]: nothing -> bool {
    if not ($file | path exists) { return false }
    let skips = (open $file).skip_binary? | default []
    let name = $exe | path basename | str replace -r '-[0-9a-f]{16}$' ''
    $skips | any {|s| $s.name == $name }
}

# Run one test binary under Darling in its own session (setsid), output to files, and kill the
# whole process group on timeout. A plain `timeout` only signals `darling`: its mldr children
# keep the output pipe open and `complete` then waits for them forever (seen: a 24 minute hang).
export def run_one [abs: string, skips: list<string>, threads: int, secs: int, --launcher: string = "darling"]: nothing -> record {
    let out = (mktemp -t darling-out-XXXXXX)
    let err = (mktemp -t darling-err-XXXXXX)
    let script = r#'out=$1; err=$2; secs=$3; shift 3
# own session + process group (pgid == pid) so one kill reaches darling and its mldr children
if command -v setsid >/dev/null 2>&1; then
  setsid "$@" </dev/null >"$out" 2>"$err" &
else
  perl -e 'use POSIX; setsid(); exec @ARGV' -- "$@" </dev/null >"$out" 2>"$err" &
fi
pid=$!
n=0
while kill -0 $pid 2>/dev/null; do
  if [ $n -ge $secs ]; then
    kill -KILL -- -$pid 2>/dev/null
    pkill -KILL -s $pid 2>/dev/null
    echo 124; exit 0
  fi
  sleep 1; n=$((n+1))
done
wait $pid; echo $?'#
    let code = (^bash -c $script bash $out $err ($secs | into string) $launcher $abs --test-threads ($threads | into string) ...$skips | str trim | into int)
    let r = { exit_code: $code, stdout: (open --raw $out), stderr: (open --raw $err) }
    rm -f $out $err
    $r
}

def "main run" [...exe: string, --allow-fail, --skip-file: path = "scripts/ci/darling_skip.toml", --test-threads: int = 1, --attempts: int = 3, --timeout-secs: int = 120] {
    if ($exe | is-empty) { error make --unspanned { msg: "no test executables supplied" } }
    if $attempts < 1 or $timeout_secs < 1 or $test_threads < 1 {
        error make --unspanned { msg: "attempts, timeout and test threads must be positive" }
    }
    let skips = skip_args $skip_file
    mut results = []
    for e in $exe {
        if (binary_skipped $e $skip_file) {
            print $"⏭ ($e) skipped, see scripts/ci/darling_skip.toml"
            continue
        }
        let abs = $e | path expand
        print $"▶ ($e)"
        # Darling flakes now and then (a binary exits 1 before main, with no output). A real
        # failure fails every attempt; a flake passes on retry and is logged, not hidden.
        mut r = { exit_code: 1, stdout: "", stderr: "" }
        mut attempt = 0
        while $r.exit_code != 0 and $attempt < $attempts {
            $attempt += 1
            # timeout: a hung darling must not stall the job (124 = timed out)
            $r = (run_one $abs $skips $test_threads $timeout_secs)
            print $"  attempt ($attempt)/($attempts): exit ($r.exit_code)"
            if $r.exit_code != 0 {
                print -e $"── ($e) attempt ($attempt) ──"
                print -e $r.stdout
                print -e $r.stderr
            }
        }
        if $r.exit_code != 0 {
            # Isolate crashes that terminate libtest before it can name further failures.
            let listing = run_one $abs [--list] $test_threads $timeout_secs
            if $listing.exit_code == 0 {
                for name in (listed_tests $listing.stdout) {
                    let probe = run_one $abs [--exact $name] $test_threads $timeout_secs
                    if $probe.exit_code != 0 {
                        print -e $"PROBE FAILED: ($name) exit ($probe.exit_code)"
                        print -e $probe.stdout
                        print -e $probe.stderr
                    }
                }
            }
        }
        if $r.exit_code == 0 {
            print $r.stdout
            if ($r.stderr | str trim) != "" { print -e $r.stderr }
        }
        if $r.exit_code == 0 and $attempt > 1 {
            print $"::warning::($e) needed ($attempt) attempts under Darling"
        }
        $results = $results | append { exe: $e, code: $r.exit_code }
    }
    if ($results | is-empty) { error make --unspanned { msg: "no test binaries ran; all were skipped" } }
    print ($results | each {|r| { exe: $r.exe, code: $r.code, result: (if $r.code == 0 { "pass" } else { "fail" }) } })
    let s = summarize $results
    print $"passed: ($s.passed), failed: ($s.failed)"
    if $s.failed > 0 and not $allow_fail { exit 1 }
}

def main [] { print "nu scripts/ci/darling_tests.nu install | build-to-file | smoke | run-list | shutdown | diagnostics" }

use std/assert
use ../ci/darling_tests.nu [test_executables compiler_diagnostics listed_tests verify_sha256 summarize skip_args binary_skipped run_one workspace_smoke_args]
use runner.nu run-tests

def artifact [exe: any, test: bool] {
    { reason: "compiler-artifact", profile: { test: $test }, executable: $exe } | to json -r
}

def "test darling tests: keeps only test artifacts with an executable" [] {
    let lines = [
        (artifact "/t/a" true)
        (artifact "/t/b" false)
        (artifact null true)
    ]
    assert equal (test_executables $lines) ["/t/a"]
}

def "test darling tests: ignores non-json and other reasons" [] {
    let other = { reason: "build-finished", success: true } | to json -r
    let lines = ["not json at all" $other (artifact "/t/a" true) ""]
    assert equal (test_executables $lines) ["/t/a"]
}

def "test darling tests: dedupes and sorts" [] {
    let lines = [
        (artifact "/t/c" true)
        (artifact "/t/a" true)
        (artifact "/t/c" true)
        (artifact "/t/b" true)
    ]
    assert equal (test_executables $lines) ["/t/a" "/t/b" "/t/c"]
}

def "test darling tests: empty input gives no executables" [] {
    assert equal (test_executables []) []
}

def "test darling tests: parse test names for crash isolation" [] {
    assert equal (listed_tests "suite::one: test\nsuite::two: benchmark\n\n1 test, 1 benchmark") ["suite::one"]
    assert equal (listed_tests "") []
}

def "test darling tests: SDK checksum rejects modified archives" [] {
    let file = mktemp -t darling-sdk-test-XXXX
    "abc" | save -f $file
    verify_sha256 $file ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
    assert error { verify_sha256 $file deadbeef }
    rm $file
}

def "test darling tests: compiler diagnostics retain rendered errors" [] {
    let msg = { reason: "compiler-message", message: { rendered: "error: settings failed" } } | to json -r
    let no_render = { reason: "compiler-message", message: { rendered: null } } | to json -r
    assert equal (compiler_diagnostics ["noise" $msg $no_render (artifact "/t/a" true)]) ["error: settings failed"]
}

def "test darling tests: summarize counts passed and failed" [] {
    let results = [{ code: 0 } { code: 1 } { code: 0 } { code: 101 }]
    let s = summarize $results
    assert equal $s.passed 2
    assert equal $s.failed 2
}

def "test darling tests: summarize of nothing is zeros" [] {
    let s = summarize []
    assert equal $s.passed 0
    assert equal $s.failed 0
}

def "test darling tests: skip_args turns the skip file into libtest flags" [] {
    let f = (mktemp -t darling-skip-XXXX.toml)
    "[[skip]]\ntest = \"a\"\nwhy = \"x\"\n[[skip]]\ntest = \"b\"\nwhy = \"y\"\n" | save -f $f
    assert equal (skip_args $f) ["--skip" "a" "--skip" "b"]
    rm $f
}

def "test darling tests: skip_args of a missing file is empty" [] {
    assert equal (skip_args /nonexistent/skip.toml) []
}

def "test darling tests: the shipped skip file names every test with a reason" [] {
    let file = open ($env.FILE_PWD | path join ../ci/darling_skip.toml)
    assert (($file.skip? | default []) | all {|s| ($s.test | str length) > 0 and ($s.why | str length) > 0 })
    assert (($file.skip_binary? | default []) | all {|s| ($s.name | str length) > 0 and ($s.why | str length) > 0 })
}

def "test darling tests: binary_skipped matches executable name without cargo hash" [] {
    let f = (mktemp -t darling-skip-XXXX.toml)
    "[[skip_binary]]\nname = \"gitkraft_core\"\nwhy = \"x\"\n" | save -f $f
    let base = "/w/target/x86_64-apple-darwin/debug/deps"
    assert (binary_skipped $"($base)/gitkraft_core-b2ee8a125fc648f9" $f)
    assert (not (binary_skipped $"($base)/gitkraft_ci-aaaaaaaaaaaaaaaa" $f))
    assert (not (binary_skipped $"($base)/gitkraft_core-aaaaaaaaaaaaaaaa" /nonexistent/skip.toml))
    rm $f
}

def "test darling tests: the guest smoke command maps Cargo paths and rejects an unreadable workspace" [] {
    let scratch = (mktemp -d -t darling-workspace-XXXXXX)
    let workspace = ($scratch | path join 'guest space' workspace)
    let host = ($scratch | path join 'host space' workspace)
    mkdir $host
    'manifest' | save ($host | path join Cargo.toml)

    let args = workspace_smoke_args $workspace $host
    assert equal $args.0 shell
    # Run the same command as the guest shell, with a fixture instead of SystemRoot.
    let command = $args | skip 2
    let result = (^sh ...$command | complete)
    let repeated = (^sh ...$command | complete)
    let mapped = (open --raw ($workspace | path join Cargo.toml))
    rm ($host | path join Cargo.toml)
    let missing = (^sh ...$command | complete)
    rm -rf $scratch

    assert equal $result.exit_code 0
    assert equal $repeated.exit_code 0
    assert equal $mapped manifest
    assert equal $missing.exit_code 1
    assert ($missing.stderr | str contains 'workspace mapping is not readable')
}

# A fake `darling`: a launcher that spawns a child outliving it and holding the output pipe.
def fake_launcher [] {
    let f = (mktemp -t fake-darling-XXXX)
    "#!/bin/sh\ncase \"$1\" in hang) (sleep 300 &); sleep 300 ;; ok) echo fine; exit 0 ;; bad) echo boom >&2; exit 3 ;; esac\n" | save -f $f
    chmod +x $f
    $f
}

def "test darling tests: run_one returns the exit code and output" [] {
    let l = fake_launcher
    let ok = run_one ok [] 1 5 --launcher $l
    assert equal $ok.exit_code 0
    assert ($ok.stdout | str contains "fine")
    let bad = run_one bad [] 1 5 --launcher $l
    assert equal $bad.exit_code 3
    assert ($bad.stderr | str contains "boom")
    rm $l
}

def "test darling tests: run_one kills a hung launcher and its children, no 24 minute hang" [] {
    let l = fake_launcher
    let t = date now
    let r = run_one hang [] 1 2 --launcher $l
    assert equal $r.exit_code 124
    assert (((date now) - $t) < 20sec)
    rm $l
}

# Integration checks use fake tools, not Darling or a Rust toolchain.
def "test darling tests: build-to-file records failures and forwards package" [] {
    let dir = mktemp --directory
    let cargo = $dir | path join cargo
    r##'#!/bin/sh
printf '%s\n' "$*" > "$FAKE_ARGS"
if [ "$FAKE_FAIL" = 1 ]; then echo '{"reason":"compiler-message","message":{"rendered":"rustc diagnostic"}}'; echo fake-build-error >&2; exit 42; fi
printf '%s\n' '{"reason":"compiler-artifact","profile":{"test":true},"executable":"/tmp/test-executable"}'
'## | save -f $cargo
    chmod +x $cargo
    let script = $env.FILE_PWD | path join ../ci/darling_tests.nu | path expand
    let output = $dir | path join build
    let args = $dir | path join args
    let path = $env.PATH | prepend $dir
    let ok = with-env { PATH: $path, FAKE_ARGS: $args, FAKE_FAIL: "0" } {
        ^nu $script build-to-file --dir $output --package gitkraft-settings | complete
    }
    assert equal $ok.exit_code 0
    assert ((open --raw $args) | str contains '-p gitkraft-settings')
    assert equal ((open --raw ($output | path join executables.txt)) | str trim) '/tmp/test-executable'
    let fail = with-env { PATH: $path, FAKE_ARGS: $args, FAKE_FAIL: "1" } {
        ^nu $script build-to-file --dir $output | complete
    }
    assert ($fail.exit_code != 0)
    # Regression: the default Darwin scope must not pull git2/vendored OpenSSL.
    let default_args = open --raw $args | str trim
    assert ($default_args | str ends-with '-p gitkraft-settings')
    assert (not ($default_args | str contains '-p gitkraft-platforms'))
    assert (not ($default_args | str contains '-p gitkraft-ci'))
    assert (not ($default_args | str contains '-p gitkraft-core'))
    assert (not ($default_args | str contains '-p gitkraft-hub'))
    assert (not ($default_args | str contains '-p gitkraft-mcp'))
    assert ((open --raw ($output | path join build-errors.log)) | str contains 'fake-build-error')
    assert ((open --raw ($output | path join build-errors.log)) | str contains 'rustc diagnostic')
    assert ((open --raw ($output | path join executables.txt)) | str trim | is-empty)
    rm -rf $dir
}

def "test darling tests: run-list retains log and propagates failure through tee" [] {
    let dir = mktemp --directory
    let launcher = $dir | path join darling
    "#!/bin/sh\necho launcher-failed >&2\nexit 2\n" | save -f $launcher
    chmod +x $launcher
    '/tmp/fake-test' | save -f ($dir | path join executables.txt)
    let script = $env.FILE_PWD | path join ../ci/darling_tests.nu | path expand
    let result = with-env { PATH: ($env.PATH | prepend $dir) } {
        ^nu $script run-list --dir $dir | complete
    }
    assert ($result.exit_code != 0)
    assert ((open --raw ($dir | path join results.log)) | str contains 'launcher-failed')
    assert ((open --raw ($dir | path join results.log)) | str contains 'failed: 1')
    rm -rf $dir
}

def "test darling tests: refuses to pass when all binaries are skipped" [] {
    let dir = mktemp --directory
    let skips = $dir | path join skips.toml
    '[[skip_binary]]
name = "fake_test"
why = "fake"
' | save -f $skips
    let script = $env.FILE_PWD | path join ../ci/darling_tests.nu | path expand
    let result = ^nu $script run /tmp/fake_test-aaaaaaaaaaaaaaaa --skip-file $skips | complete
    assert ($result.exit_code != 0)
    assert ($result.stderr | str contains 'no test binaries ran')
    rm -rf $dir
}

def main [] { run-tests }

#!/usr/bin/env nu
# GitKraft · test_winget_known.nu — where winget-pkgs keeps a package

use std/assert
use runner.nu *
use ../ci/winget_known.nu [manifest_path]

def "test winget: the manifest folder is the lowercase first letter, then the parts of the id" [] {
    assert equal (manifest_path "SorinIrimies.GitKraft") "manifests/s/SorinIrimies/GitKraft"
    assert equal (manifest_path "Microsoft.PowerToys") "manifests/m/Microsoft/PowerToys"
}

def main [] { run-tests }

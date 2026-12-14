#!/usr/bin/env nu
# ──────────────────────────────────────────────────────────────────────────────
# GitKraft — is a package already in microsoft/winget-pkgs?
# ──────────────────────────────────────────────────────────────────────────────
# The winget-releaser action fails when the package is not there yet (the first
# version is submitted by hand), which turns the whole release red. This writes
# `known=true|false` to $GITHUB_OUTPUT and warns instead of failing.
#
# Usage: nu scripts/ci/winget_known.nu <Publisher.Package>
#   needs $env.WINGET_TOKEN
# ──────────────────────────────────────────────────────────────────────────────

# `SorinIrimies.GitKraft` → `manifests/s/SorinIrimies/GitKraft`, the folder winget-pkgs keeps it in.
export def manifest_path [id: string]: nothing -> string {
    let parts = $id | split row "."
    $"manifests/($parts.0 | str substring 0..0 | str lowercase)/($parts | str join '/')"
}

def main [id: string] {
    let url = $"https://api.github.com/repos/microsoft/winget-pkgs/contents/(manifest_path $id)"
    let code = http get --allow-errors --full --headers [Authorization $"Bearer ($env.WINGET_TOKEN? | default '')" Accept application/vnd.github+json User-Agent winget-known] $url | get status
    let known = $code == 200
    if not $known {
        print $"::warning::($id) is not in winget-pkgs yet \(HTTP ($code)); submit the first version by hand \(packaging/STORES.md\). Skipped."
    }
    $"known=($known)\n" | save --append ($env.GITHUB_OUTPUT? | default "/dev/null")
}

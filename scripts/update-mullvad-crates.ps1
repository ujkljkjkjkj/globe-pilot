# SPDX-License-Identifier: GPL-3.0-or-later
#
# Copies Mullvad's own Rust crates, unchanged, from one release tag of the Mullvad VPN app
# (https://github.com/mullvad/mullvadvpn-app) into vendor/mullvad.
#
# Why not a normal git dependency: Cargo checks out the whole mullvadvpn-app repository, and on
# Windows that fails because some of its files have paths longer than 260 characters.
#
# Usage (from the project folder):
#   powershell -ExecutionPolicy Bypass -File scripts\update-mullvad-crates.ps1 -Tag 2026.7-beta1
#   ... -Tag 2026.7-beta1 -Repository C:\path\to\a\local\clone   (no download)
#
# Needs git. After running it, build and run the tests, then update TESTED_VERSIONS in
# src-tauri/src/hub.rs.

param(
    [Parameter(Mandatory = $true)][string]$Tag,
    [string]$Repository = 'https://github.com/mullvad/mullvadvpn-app.git'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'vendor\mullvad'

$crates = @(
    'mullvad-management-interface',
    'mullvad-types',
    'mullvad-paths',
    'mullvad-version',
    'talpid-error',
    'talpid-types'
)
$extraFiles = @(
    'Cargo.toml',
    'LICENSE.md',
    'dist-assets/desktop-product-version.txt',
    'dist-assets/android-version-name.txt'
)

# A short temporary folder, so long paths don't matter.
$work = Join-Path ([IO.Path]::GetTempPath()) ("gp-mv-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $archive = Join-Path $work 'src.tar'
    if (Test-Path $Repository) {
        & git -C $Repository --no-optional-locks archive --format=tar -o $archive $Tag @crates @extraFiles
        if ($LASTEXITCODE -ne 0) { throw "git archive failed for tag $Tag" }
        $commit = (& git -C $Repository --no-optional-locks rev-parse "$Tag^{commit}").Trim()
    } else {
        $clone = Join-Path $work 'repo'
        & git clone --quiet --depth 1 --branch $Tag --filter=blob:none --no-checkout $Repository $clone
        if ($LASTEXITCODE -ne 0) { throw "git clone failed for tag $Tag" }
        & git -C $clone archive --format=tar -o $archive HEAD @crates @extraFiles
        if ($LASTEXITCODE -ne 0) { throw "git archive failed for tag $Tag" }
        $commit = (& git -C $clone rev-parse 'HEAD^{commit}').Trim()
    }

    $extracted = Join-Path $work 'out'
    New-Item -ItemType Directory -Path $extracted | Out-Null
    & tar -xf $archive -C $extracted
    if ($LASTEXITCODE -ne 0) { throw 'tar failed' }

    # The workspace manifest: Mullvad's own, with the member list cut down to the copied crates.
    $manifest = Get-Content -Raw (Join-Path $extracted 'Cargo.toml')
    $members = ($crates + 'mullvad-types/intersection-derive' | ForEach-Object { "  `"$_`"" }) -join ",`n"
    # The arrays hold plain strings, so the first "]" closes them.
    $manifest = [regex]::Replace($manifest, '\nmembers = \[[^\]]*\]', "`nmembers = [`n$members`n]")
    $manifest = [regex]::Replace($manifest, '\nexclude = \[[^\]]*\]', '')
    $manifest = [regex]::Replace($manifest, '\ndefault-members = \[[^\]]*\]', '')
    if ($manifest -notmatch '\[workspace\.package\]' -or $manifest -notmatch '\[workspace\.dependencies\]') {
        throw 'The workspace manifest lost its [workspace.package] or [workspace.dependencies] table'
    }
    $header = "# Copied from mullvadvpn-app tag $Tag (commit $commit) by scripts/update-mullvad-crates.ps1.`n" +
              "# Changed: the workspace member list only lists the copied crates.`n"
    Set-Content -Path (Join-Path $extracted 'Cargo.toml') -Value ($header + $manifest) -Encoding utf8 -NoNewline

    New-Item -ItemType Directory -Force -Path $target | Out-Null
    Get-ChildItem -Force $target | Remove-Item -Recurse -Force
    Copy-Item -Recurse -Path (Join-Path $extracted '*') -Destination $target

    $notice = @"
# Mullvad crates (copied, unchanged)

These folders are copied without changes from the Mullvad VPN app,
https://github.com/mullvad/mullvadvpn-app, tag ``$Tag`` (commit ``$commit``).
Copyright (C) Mullvad VPN AB. Licensed GPL-3.0-or-later, see LICENSE.md in this folder.

Copied crates: $($crates -join ', ') (with mullvad-types/intersection-derive), plus the two
version files in dist-assets that mullvad-version's build script reads.

The only edited file is Cargo.toml (the workspace manifest), whose member list was cut down to the
copied crates.

To update, run ``scripts/update-mullvad-crates.ps1 -Tag <new tag>``.
"@
    Set-Content -Path (Join-Path $target 'VENDORED.md') -Value $notice -Encoding utf8
    Write-Host "Copied Mullvad crates from $Tag ($commit) to $target"
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}

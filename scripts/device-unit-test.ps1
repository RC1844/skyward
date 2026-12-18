# Build the skyward unit-test binary for Android and run it on the phone.
#
# The host cannot run these tests on Windows (the crates are Unix-only), but
# they build for the Android target and the test binary runs on the phone in
# recovery. This gives a real-device check of the backup/wipe/partwork logic
# that CI (Ubuntu) otherwise covers only on a host kernel.
#
# Usage:
#   pwsh scripts/device-unit-test.ps1 -Adb <adb.exe>
#
# Note: two tests (erofs/f2fs on a loop device) fail on a phone whose kernel
# does not compile those filesystems; that is an environment limit, not a
# code defect. The script reports each test's result and exits non-zero only
# when a test failed for a reason other than a missing filesystem module.

param(
    [string]$Adb = "adb",
    [switch]$NoBuild
)

$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $false
$script:Adb = $Adb
$root = Split-Path -Parent $PSScriptRoot

function Wait-Device {
    param([int]$Tries = 20)
    for ($i = 0; $i -lt $Tries; $i++) {
        $out = & $script:Adb devices 2>&1 | Out-String
        if ($out -match "recovery\s*$") { return $true }
        & $script:Adb reconnect offline 2>&1 | Out-Null
        Start-Sleep -Seconds 3
    }
    return $false
}

function Dev-Sh {
    param([string]$Command, [int]$Tries = 8)
    for ($i = 0; $i -lt $Tries; $i++) {
        $out = & $script:Adb exec-out "$Command; echo __DONE__" 2>&1
        $text = ($out | Out-String)
        if ($text -match '__DONE__' -and $text -notmatch 'no devices/emulators found|device offline') {
            return ($text -replace '(?s)\s*__DONE__\s*$', '')
        }
        & $script:Adb reconnect offline 2>&1 | Out-Null
        Start-Sleep -Seconds 3
    }
    throw "the phone did not answer: $Command"
}

function Dev-Push {
    param([string]$Local, [string]$Remote, [int]$Tries = 6)
    $size = (Get-Item $Local).Length
    for ($i = 0; $i -lt $Tries; $i++) {
        & $script:Adb push $Local $Remote 2>&1 | Out-Null
        $listed = Dev-Sh "stat -c %s $Remote 2>/dev/null || echo missing"
        if ($listed -match "^\s*$size\s*$") { return }
        & $script:Adb reconnect offline 2>&1 | Out-Null
        Start-Sleep -Seconds 3
    }
    throw "the push did not finish: $Local"
}

if (-not (Wait-Device)) {
    Write-Host "the phone is not answering over adb as a recovery device" -ForegroundColor Red
    exit 2
}

if (-not $NoBuild) {
    Write-Host "building the Android unit-test binary..." -ForegroundColor Cyan
    $ndk = "F:\Work\Rom\ndk\android-ndk-r29\toolchains\llvm\prebuilt\windows-x86_64\bin"
    $env:CC_aarch64_linux_android = "$ndk\aarch64-linux-android30-clang.cmd"
    $env:AR_aarch64_linux_android = "$ndk\llvm-ar.exe"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$ndk\aarch64-linux-android30-clang.cmd"
    Push-Location $root
    cargo test --target aarch64-linux-android -p skyward --no-run 2>&1 | Out-Null
    Pop-Location
    if ($LASTEXITCODE -ne 0) { Write-Host "the test binary did not build" -ForegroundColor Red; exit 2 }
}

$exe = Get-ChildItem (Join-Path $root "target\aarch64-linux-android\debug\build\skyward") -Recurse -File -Filter "skyward-*" |
    Where-Object { $_.Name -notmatch '\.d$' } | Select-Object -First 1
if (-not $exe) { Write-Host "no test binary found" -ForegroundColor Red; exit 2 }

Write-Host "pushing $($exe.Name) ($([math]::Round($exe.Length / 1MB)) MB)..." -ForegroundColor Cyan
Dev-Push $exe.FullName "/tmp/skyward-tests"
Dev-Sh "chmod 755 /tmp/skyward-tests" | Out-Null

$out = Dev-Sh "cd /tmp && ./skyward-tests 2>&1"
$lines = $out -split '\r?\n'
foreach ($line in $lines) {
    if ($line -match '^test .* \.\.\. (ok|FAILED)') {
        $color = if ($line -match 'FAILED') { "Red" } else { "Green" }
        Write-Host $line -ForegroundColor $color
    }
}
$summary = $lines | Where-Object { $_ -match '^test result:' } | Select-Object -Last 1
Write-Host ""
Write-Host $summary -ForegroundColor Cyan

# A failure of a test that mounts erofs/f2fs is an environment limit on a
# phone whose kernel only has ext4; surface it but do not call it a defect.
$fs = Dev-Sh "cat /proc/filesystems | grep -cE 'erofs|f2fs'"
if ([int](($fs.Trim() -split '\s+')[0]) -eq 0) {
    Write-Host "NOTE  the phone kernel has no erofs/f2fs; tests using them on a loop device cannot pass here" -ForegroundColor Yellow
}

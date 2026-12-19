# Automated on-device checks for the Skyward recovery on a phone reached over
# adb (a begonia in recovery, or any phone whose image carries the probes).
#
# Each check prints PASS or FAIL with the evidence it saw, and the script
# ends with a summary and a non-zero exit code when any check failed.
#
# Usage:
#   pwsh scripts/device-test.ps1 [-Adb <path>] [-Credential 1234] [-SkipWlan]
#
# Requirements: the phone is in recovery, adbd answers as a recovery device
# (see `adb devices`), and the image being tested is the one flashed.

param(
    [string]$Adb = "adb",
    [string]$Credential = "1234",
    [switch]$SkipWlan,
    [switch]$AutoUnlock,
    [int]$WlanSeconds = 35
)

$ErrorActionPreference = "Stop"
# Native tools (adb) write progress to their standard error; under Windows
# PowerShell 5.1 that would end the run. PowerShell 7 is what this script is
# written for, and there it does not happen.
$PSNativeCommandUseErrorActionPreference = $false
$script:Adb = $Adb
$script:pass = 0
$script:fail = 0
$script:failures = @()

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

# Runs one shell line on the phone and returns its output; retries the whole
# call when the link drops under it.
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
        if ($listed -match "^\s*$size\s*$") { return "pushed $size bytes" }
        & $script:Adb reconnect offline 2>&1 | Out-Null
        Start-Sleep -Seconds 3
    }
    throw "the push did not finish: $Local"
}

function Check {
    param([string]$Name, [bool]$Ok, [string]$Evidence = "")
    if ($Ok) {
        $script:pass++
        Write-Host ("PASS  {0}" -f $Name) -ForegroundColor Green
    } else {
        $script:fail++
        $script:failures += $Name
        Write-Host ("FAIL  {0}" -f $Name) -ForegroundColor Red
    }
    if ($Evidence) { Write-Host ("      {0}" -f $Evidence) }
}

if (-not (Wait-Device)) {
    Write-Host "the phone is not answering over adb as a recovery device" -ForegroundColor Red
    exit 2
}

# The probes live in the recovery binary; push it to /tmp once.
Dev-Push (Join-Path (Split-Path -Parent $PSScriptRoot) "target\aarch64-linux-android\release\skyward") "/tmp/skyward.test" | Out-Null
Dev-Sh "chmod 755 /tmp/skyward.test" | Out-Null

# --- 1. The running image and kernel ----------------------------------------
$recovery = Dev-Sh "getprop init.svc.recovery"
Check "recovery service is running" ($recovery -match "running") $recovery.Trim()

$kernel = Dev-Sh "uname -r"
Check "kernel is the one matched to the vendor modules (gf5482f5)" ($kernel -match "gf5482f58b813") $kernel.Trim()

# --- 2. DE (device-encrypted) storage is readable ---------------------------
$userDe = Dev-Sh "ls /data/user_de/0 2>/dev/null | head -3 | tr '\n' ' '"
Check "DE user storage lists plaintext package names" ($userDe -match "android|com\.") ($userDe.Trim())

$top = Dev-Sh "ls /data 2>/dev/null | grep -cE '^(app|system_de|user_de|unencrypted)$'"
Check "DE /data top-level directories are plaintext" ([int]($top.Trim() | Select-Object -First 1) -ge 3) ("matched=" + ($top.Trim() -replace '\s+',' '))

# --- 3. Unlock with the credential opens CE ---------------------------------
$unlocked = Dev-Sh "cd /tmp && ./skyward.test data --credential $Credential 2>&1 | tail -1"
Check "CE unlocks with the credential (every user's own files can be read)" ($unlocked -match "every user's own files can be read") $unlocked.Trim()

# --- 4. The three fscrypt keys are with the kernel (after the unlock) -------
$keys = Dev-Sh "cat /proc/keys 2>/dev/null | grep -c '\._fscrypt'"
Check "fscrypt keys are held by the kernel (3: shared DE, user DE, CE)" ([int]($keys.Trim() | Select-Object -First 1) -ge 3) ("count=" + ($keys.Trim() -replace '\s+',' '))

# --- 5. Android-standard storage mount points and aliases -------------------
$links = Dev-Sh "readlink /storage/emulated/0; readlink /storage/self/primary; ls /storage | grep -E '^[0-9A-F]{4}-[0-9A-F]{4}$' | head -1"
Check "internal storage has /storage/emulated/0" ($links -match "/sdcard") (($links -split '\s+')[0])
Check "primary storage link names /storage/emulated/0" ($links -match "/storage/emulated/0") (($links -split '\s+')[1])
$uuid = ($links -split '\s+' | Where-Object { $_ -match '^[0-9A-F]{4}-[0-9A-F]{4}$' } | Select-Object -First 1)
Check "the card is named by its vfat UUID under /storage" ([bool]$uuid) ($uuid)
if ($uuid) {
    $cardLink = Dev-Sh "readlink /storage/$uuid"
    Check "the UUID link points at the card's mount point" ($cardLink -match "/mnt/card") $cardLink.Trim()
}

# --- 6. MTP offers the internal storage and the card together ---------------
$offeredLocked = Dev-Sh "grep -E 'mtp: the computer is offered' /skyward/run/recovery.log | grep '/mnt/card' | grep -v '/sdcard' | head -1"
Check "MTP offered only the card while data was locked" ($offeredLocked -match '/mnt/card' -and $offeredLocked -notmatch '/sdcard') $offeredLocked.Trim()
# The MTP service follows the pages' own state: only the PIN on the phone's
# screen (not this script's CLI unlock) tells it the owner's files are open.
# -AutoUnlock types it on the panel itself: the keypad of widgets.rs is four
# rows of three round keys, 76 dp wide with 30/18 dp gaps, bottom-aligned on
# the screen the configuration gives (begonia: 1080x2340 at 440 dpi, so 1 dp
# = 2.75 px), and the panel answers /dev/input/event2 in screen pixels.
if ($AutoUnlock -and [int]((Dev-Sh "grep -c 'characters entered' /skyward/run/recovery.log").Trim() -split '\s+')[0] -eq 0) {
    # Centres read off the live page (2026-12-19, the PIN typed and the
    # storage offered after): rows 1..9 step 94 dp (258 px) apart from
    # y=1389, the last row holds erase, 0 and confirm at y=2163.
    $keys = @{
        '1' = @(249, 1389); '2' = @(540, 1389); '3' = @(832, 1389)
        '4' = @(249, 1647); '5' = @(540, 1647); '6' = @(832, 1647)
        '7' = @(249, 1905); '8' = @(540, 1905); '9' = @(832, 1905)
        '0' = @(540, 2163)
    }
    # The panel may be asleep: one touch on a blank spot wakes it, and is
    # not taken for a key. A lit panel is left alone: tapping a keypad key
    # to "wake" it would type that digit into the code.
    $lines = @('ev=/dev/input/event2',
        'tap() { sendevent $ev 3 47 0; sendevent $ev 3 57 0; sendevent $ev 3 53 $1; sendevent $ev 3 54 $2; sendevent $ev 1 330 1; sendevent $ev 0 0 0; sleep 0.12; sendevent $ev 3 57 4294967295; sendevent $ev 1 330 0; sendevent $ev 0 0 0; }',
        'if [ "$(cat /sys/class/leds/lcd-backlight/brightness 2>/dev/null)" = "0" ]; then tap 540 500; sleep 1.5; fi')
    foreach ($ch in $Credential.ToCharArray()) {
        $xy = $keys[[string]$ch]
        if ($xy) { $lines += "tap $($xy[0]) $($xy[1]); sleep 0.5" }
    }
    $lines += 'sleep 0.8; tap 832 2163; sleep 2'
    & $script:Adb shell ($lines -join "`n") | Out-Null
    # The opening runs on a thread of its own; wait for the offer to follow.
    for ($i = 0; $i -lt 10; $i++) {
        $last = Dev-Sh "grep -E 'mtp: the computer is offered' /skyward/run/recovery.log | tail -1"
        if ($last -match '/sdcard' -and $last -match '/mnt/card') { break }
        Start-Sleep -Seconds 1
    }
}
$uiUnlocked = Dev-Sh "grep -c 'characters entered' /skyward/run/recovery.log"
if ([int]($uiUnlocked.Trim() | Select-Object -First 1) -gt 0) {
    $offered = Dev-Sh "grep -E 'mtp: the computer is offered' /skyward/run/recovery.log | tail -1"
    Check "MTP offers internal storage and the card together after unlock" ($offered -match '/sdcard' -and $offered -match '/mnt/card') $offered.Trim()
} else {
    Write-Host "NOTE  the phone is on the lock screen: enter the PIN on it, then run this script again to check MTP offers both storages" -ForegroundColor Yellow
}
# The card is handed to the computer writable: a regression left it read-only
# for the whole MTP session (start filled `offered` so the remount never ran).
# A write probe on the mount catches that; reading the mount options alone
# would miss a remount that happened but then got undone.
$cardRw = Dev-Sh "touch /mnt/card/.device-test-probe 2>/dev/null && echo yes || echo no; rm -f /mnt/card/.device-test-probe 2>/dev/null"
Check "the card is writable for the computer" ($cardRw -match "yes") ("write probe=" + ($cardRw.Trim() -split '\s+')[0])
$noMtpStart = Dev-Sh "grep -c 'file transfer did not start' /skyward/run/recovery.log"
Check "file transfer started without a card-remount error" ([int]($noMtpStart.Trim() | Select-Object -First 1) -eq 0) ("start errors=" + ($noMtpStart.Trim() -replace '\s+',' '))

# --- 7. No recovery failure (update page and others) ------------------------
$failedLog = Dev-Sh "grep -cE 'recovery failed|panicked' /skyward/run/recovery.log"
Check "no recovery failure in the log" ([int]($failedLog.Trim() | Select-Object -First 1) -eq 0) ("count=" + ($failedLog.Trim() -replace '\s+',' '))

# --- 8. Wi-Fi brings up and scans -------------------------------------------
if (-not $SkipWlan) {
    # When the Wi-Fi page already has the WLAN on, its own supplicant owns
    # the control socket; a separate `skyward wlan` run would try to start a
    # second supplicant and its INTERFACE_ADD answers FAIL. In that case
    # check what the UI's own run left behind.
    $wpa = Dev-Sh "ps -A -o NAME | grep -c '^wpa_supplicant$'"
    $wpaUp = ([int](($wpa.Trim() -split '\s+')[0]) -gt 0)
    if ($wpaUp) {
        $iface = Dev-Sh "test -d /sys/class/net/wlan0 && echo yes || echo no"
        Check "Wi-Fi is on already (wlan0 exists, supplicant running)" ($iface -match "yes") ("wlan0=" + $iface.Trim() + "; wpa_supplicant running")
        $sock = Dev-Sh "test -S /dev/socket/wpa_wlan0 && echo yes || echo no"
        Check "Wi-Fi control socket is in place" ($sock -match "yes") $sock.Trim()
    } else {
        # The UI's own WLAN thread may have run wmt_loader moments before and
        # left the chip settling, or a previous failed try leaves a supplicant
        # shutting down: INTERFACE_ADD then answers FAIL on a working phone.
        # The clean-run check is retried, and any one pass counts.
        $wlan = ""
        $powerLine = ""
        $nets = ""
        for ($try = 1; $try -le 3; $try++) {
            if ($try -gt 1) {
                Dev-Sh "pkill -f '^/system/bin/wpa_supplicant' 2>/dev/null; sleep 10" | Out-Null
            }
            $wlan = Dev-Sh "cd /tmp && timeout $($WlanSeconds + 25) ./skyward.test wlan --seconds $WlanSeconds --scan 2>&1 | tail -20"
            $powerLine = ($wlan -split '\n' | Where-Object { $_ -match 'power:' } | Select-Object -Last 1)
            $nets = ([regex]::Match($wlan, 'networks: (\d+)')).Groups[1].Value
            # The power can come up while the scan still answers FAIL, or the
            # scan may finish before any network shows: only a pass with both
            # counts as one, and anything less is tried again.
            if ($wlan -match "power: On" -and $nets -ne "" -and [int]$nets -gt 0) { break }
        }
        Check "Wi-Fi comes up (power: On)" ($wlan -match "power: On") ($powerLine ?? "").Trim()
        Check "Wi-Fi scan finds networks" ($nets -ne "" -and [int]$nets -gt 0) ("networks=" + $nets)
    }
}

# --- 9. The touch panel is there (its firmware loads a few seconds in) -------
$touch = Dev-Sh "grep -c 'NVTCapacitiveTouchScreen' /proc/bus/input/devices"
Check "the touch panel is registered as an input device" ([int]($touch.Trim() | Select-Object -First 1) -ge 1) ("devices=" + ($touch.Trim() -replace '\s+',' '))
$noPanel = Dev-Sh "grep -c 'no touch panel came up' /skyward/run/recovery.log"
Check "the UI found the touch panel (no keys-only fallback)" ([int]($noPanel.Trim() | Select-Object -First 1) -eq 0) ("no-panel lines=" + ($noPanel.Trim() -replace '\s+',' '))

# --- 10. Update/merge say no A/B device on this A-only phone, not crash ------
# begonia has no slots, so the update page's merge path cannot be driven; the
# CLI reads the same state and must say so plainly rather than ending the UI.
$upd = Dev-Sh "cd /tmp && ./skyward.test update 2>&1 | head -1"
Check "update says no A/B device on A-only (no crash)" ($upd -match "not an A/B device") $upd.Trim()
$mrg = Dev-Sh "cd /tmp && ./skyward.test merge 2>&1 | head -1"
Check "merge says no A/B device on A-only (no crash)" ($mrg -match "not an A/B device") $mrg.Trim()

Write-Host ""
Write-Host ("{0} passed, {1} failed" -f $script:pass, $script:fail) -ForegroundColor ($(if ($script:fail -eq 0) { "Green" } else { "Red" }))
if ($script:fail -gt 0) {
    Write-Host ("failed: " + ($script:failures -join ", ")) -ForegroundColor Red
    exit 1
}
exit 0

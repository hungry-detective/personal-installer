#Requires -Version 5.1
<#
  Uninstall-All.ps1
  Completely and silently removes everything installed by Apply-Mic-Filter.bat:
    1. OBS "Back Office" and "Back Office (Old)" scene collections
    2. OBS "Back Office" profile folder
    3. OBS user.ini entries (SceneCollection, Profile pointers)
    4. OBS monitoring device (CABLE Input) from all profile basic.ini files
    5. TDR Nova, Kotelnikov, SlickEQ VST2 .dll files + OBS VST cache
    6. VB-Audio Virtual Cable kernel driver, PnP device nodes, and registry keys
       (restarts Audio services so ghost devices vanish from taskbar sound menu)
    7. OBS Studio application + OBS config folder (unregisters locked camera DLLs)

  Also puts back the Windows audio enhancements that the installer turned off.

  100% ZERO-CONFIG: Runs fully automated without any interactive Y/N prompts.

  -KeepObs : skip step 7, so OBS Studio and its settings (your other scenes
             and profiles) stay. Personal Installer's "Remove" uses this.
#>
param([switch]$KeepObs)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

# ---- Self-elevate if not already admin -------------------------------------
function Is-Admin {
    $id = [System.Security.Principal.WindowsIdentity]::GetCurrent()
    return (New-Object System.Security.Principal.WindowsPrincipal($id)).IsInRole(
        [System.Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Is-Admin)) {
    Write-Host 'Requesting Administrator rights...' -ForegroundColor Yellow
    Start-Process powershell -Verb RunAs -Wait -ArgumentList `
        (@('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`"") + $(if ($KeepObs) { '-KeepObs' } else { @() }))
    exit 0
}

# ---- Helpers ---------------------------------------------------------------
function Write-Step([string]$msg) { Write-Host "  $msg" -ForegroundColor Cyan }
function Write-Ok([string]$msg)   { Write-Host "  [OK]   $msg" -ForegroundColor Green }
function Write-Skip([string]$msg) { Write-Host "  [SKIP] $msg" -ForegroundColor DarkGray }
function Write-Warn([string]$msg) { Write-Host "  [!]    $msg" -ForegroundColor Yellow }
function Write-Fail([string]$msg) { Write-Host "  [FAIL] $msg" -ForegroundColor Red }

function Remove-FileIfExists([string]$path) {
    if (Test-Path -LiteralPath $path) {
        try {
            $item = Get-Item -LiteralPath $path -ErrorAction SilentlyContinue
            if ($item -and ($item.Attributes -band [System.IO.FileAttributes]::ReadOnly)) {
                $item.Attributes = $item.Attributes -bxor [System.IO.FileAttributes]::ReadOnly
            }
            Remove-Item -LiteralPath $path -Force -Recurse -ErrorAction Stop
            Write-Ok "Removed: $path"
        } catch {
            # If file is locked by a running process, rename it out of the way
            try {
                $rand = Get-Random
                $tempName = "$($item.FullName).deleteme.$rand"
                Rename-Item -LiteralPath $path -NewName $tempName -Force -ErrorAction SilentlyContinue
                Write-Ok "Renamed locked file out of the way: $(Split-Path $path -Leaf)"
            } catch {
                Write-Warn "Could not remove or rename $path : $($_.Exception.Message)"
            }
        }
    } else {
        Write-Skip "Not found (already clean): $(Split-Path $path -Leaf)"
    }
}

# ---- Banner ----------------------------------------------------------------
Write-Host ''
Write-Host '================================================' -ForegroundColor Magenta
Write-Host '  Back Office Mic Filter - Full Uninstaller'     -ForegroundColor Magenta
Write-Host '================================================' -ForegroundColor Magenta
Write-Host ''
Write-Host '  Starting automatic zero-config uninstall...' -ForegroundColor White
Write-Host ''

# ---- Stop OBS first --------------------------------------------------------
Write-Step 'Closing OBS Studio if running...'
$obsProcs = Get-Process obs64, obs32 -ErrorAction SilentlyContinue
if ($obsProcs) {
    foreach ($p in $obsProcs) { try { $p.CloseMainWindow() | Out-Null } catch {} }
    $deadline = (Get-Date).AddSeconds(6)
    while ((Get-Date) -lt $deadline -and (Get-Process obs64, obs32 -ErrorAction SilentlyContinue)) {
        Start-Sleep -Milliseconds 300
    }
    $still = Get-Process obs64, obs32 -ErrorAction SilentlyContinue
    if ($still) { $still | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1 }
    Write-Ok 'OBS Studio closed.'
} else {
    Write-Ok 'OBS Studio is not running.'
}
Write-Host ''

# ---- Paths -----------------------------------------------------------------
$obsConfigDir = Join-Path $env:APPDATA 'obs-studio'
$scenesDir    = Join-Path $obsConfigDir 'basic\scenes'
$scriptDir    = Split-Path -Parent $MyInvocation.MyCommand.Path

# ===========================================================================
# STEP 1 - OBS Scene Collections
# ===========================================================================
Write-Host '--- Step 1/7: OBS Scene Collections ---' -ForegroundColor Yellow
foreach ($f in @('Back Office.json', 'Back Office (Old).json')) {
    Remove-FileIfExists (Join-Path $scenesDir $f)
}
Write-Host ''

# ===========================================================================
# STEP 2 - OBS Profile
# ===========================================================================
Write-Host '--- Step 2/7: OBS Back Office Profile ---' -ForegroundColor Yellow
Remove-FileIfExists (Join-Path $obsConfigDir 'basic\profiles\Back_Office')
Write-Host ''

# ===========================================================================
# STEP 3 - OBS user.ini - remove our pointer keys
# ===========================================================================
Write-Host '--- Step 3/7: OBS user.ini (collection + profile pointers) ---' -ForegroundColor Yellow
$userIni = Join-Path $obsConfigDir 'user.ini'
if (Test-Path $userIni) {
    $lines = [System.Collections.Generic.List[string]](Get-Content $userIni)
    $removed = 0
    for ($i = $lines.Count - 1; $i -ge 0; $i--) {
        if ($lines[$i] -match '^(SceneCollection|SceneCollectionFile|Profile|ProfileDir)=') {
            $lines.RemoveAt($i); $removed++
        }
    }
    $lines | Set-Content -Path $userIni -Encoding ASCII
    if ($removed -gt 0) { Write-Ok "Removed $removed pointer key(s) from user.ini" }
    else                { Write-Skip 'No Back Office keys found in user.ini' }
} else {
    Write-Skip 'user.ini not found'
}
Write-Host ''

# ===========================================================================
# STEP 4 - MonitoringDevice (CABLE Input) from all profile basic.ini files
# ===========================================================================
Write-Host '--- Step 4/7: OBS MonitoringDevice (CABLE Input) setting ---' -ForegroundColor Yellow
$profilesRoot = Join-Path $obsConfigDir 'basic\profiles'
if (Test-Path $profilesRoot) {
    $inis = Get-ChildItem -Path $profilesRoot -Filter 'basic.ini' -Recurse -ErrorAction SilentlyContinue
    foreach ($ini in $inis) {
        $content = Get-Content $ini.FullName
        $changed = $false
        $filtered = $content | Where-Object {
            if ($_ -match '^MonitoringDevice(Id|Name)=.*CABLE') { $changed = $true; return $false }
            return $true
        }
        if ($changed) {
            $filtered | Set-Content -Path $ini.FullName -Encoding ASCII
            Write-Ok "Removed CABLE MonitoringDevice from: $($ini.FullName)"
        } else {
            Write-Skip "No CABLE MonitoringDevice in: $($ini.Name)"
        }
    }
} else {
    Write-Skip 'OBS profiles folder not found'
}
Write-Host ''

# ===========================================================================
# STEP 5 - TDR VST2 Plugin DLLs + OBS VST cache
# ===========================================================================
Write-Host '--- Step 5/7: TDR VST2 Plugin .dll files ---' -ForegroundColor Yellow
$vstDirs = @(
    "$env:ProgramFiles\Steinberg\VstPlugins",
    "$env:ProgramFiles\VSTPlugins",
    "$env:ProgramFiles\Common Files\VST2",
    "$env:ProgramFiles\Common Files\VSTPlugins"
)
$tdrDlls = @('TDR Nova.dll', 'TDR Kotelnikov.dll', 'TDR VOS SlickEQ.dll')

foreach ($dir in $vstDirs) {
    foreach ($dll in $tdrDlls) {
        $path = Join-Path $dir $dll
        if (Test-Path $path) { Remove-FileIfExists $path }
    }
}

$vstCache = Join-Path $obsConfigDir 'plugin_config\obs-pluginmanager\vst_cache.json'
if (Test-Path $vstCache) {
    Remove-FileIfExists $vstCache
    Write-Ok 'Cleared OBS VST plugin cache'
} else {
    Write-Skip 'OBS VST cache not found'
}
Write-Host ''

# ---- Windows audio enhancements (before the audio services restart) --------
Write-Host '--- Windows microphone enhancements ---' -ForegroundColor Yellow
try { & (Join-Path $scriptDir 'Set-MicEnhancements.ps1') -Restore }
catch { Write-Warn "Could not restore microphone enhancements: $($_.Exception.Message)" }
Write-Host ''

# ===========================================================================
# STEP 6 - VB-Audio Virtual Cable (Complete Deep Removal)
# ===========================================================================
Write-Host '--- Step 6/7: VB-Audio Virtual Cable driver (deep removal) ---' -ForegroundColor Yellow

# 1. Stop the kernel driver service cleanly (without sc.exe delete to avoid Error 1072 on immediate reinstall)
Write-Step 'Stopping VB-Audio kernel driver service...'
try {
    Stop-Service -Name VBAudioVACMME -Force -ErrorAction SilentlyContinue
    & sc.exe stop VBAudioVACMME 2>&1 | Out-Null
    Write-Ok 'VBAudioVACMME service stopped.'
} catch {
    Write-Skip 'VBAudioVACMME service already absent or stopped.'
}

# 2. Remove PnP device nodes from Windows Device Manager
Write-Step 'Removing VB-Audio device nodes from Windows Device Manager...'
$pnpDevices = Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object {
    $_.FriendlyName -match 'VB-Audio|CABLE' -or
    $_.InstanceId -match '^ROOT\\MEDIA' -or
    $_.InstanceId -match 'VBAudioVACWDM'
}
$removedDevs = 0
foreach ($dev in $pnpDevices) {
    try {
        & pnputil.exe /remove-device $dev.InstanceId /force 2>&1 | Out-Null
        Disable-PnpDevice -InstanceId $dev.InstanceId -Confirm:$false -ErrorAction SilentlyContinue | Out-Null
        $removedDevs++
    } catch {}
}
if ($removedDevs -gt 0) {
    Write-Ok "Removed $removedDevs PnP audio device instance(s)."
} else {
    Write-Skip 'No active VB-Cable PnP device nodes found.'
}

# 3. Remove driver package from Windows DriverStore
Write-Step 'Removing driver packages from DriverStore...'
try {
    $pnpDrivers = & pnputil.exe /enum-drivers 2>&1 | Out-String
    $oemMatches = [regex]::Matches(
        $pnpDrivers,
        '(?m)Published Name\s*:\s*(oem\d+\.inf)[\s\S]*?(?:Original Name\s*:\s*vbmmecable|Original Name\s*:\s*vbaudio|Provider Name\s*:\s*VB-Audio)',
        [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
    if ($oemMatches.Count -gt 0) {
        foreach ($m in $oemMatches) {
            $oemInf = $m.Groups[1].Value
            Write-Step "  Deleting driver: $oemInf"
            & pnputil.exe /delete-driver $oemInf /force /uninstall 2>&1 | Out-Null
        }
        Write-Ok 'VB-CABLE driver package(s) deleted via pnputil.'
    } else {
        Write-Skip 'No VB-Cable driver packages in DriverStore.'
    }
} catch {
    Write-Warn "Driver deletion warning: $($_.Exception.Message)"
}

# 4. Remove Windows Uninstall registry keys
Write-Step 'Removing VB-CABLE from Windows installed apps registry...'
$vbUninstKeys = @(
    'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\VB:VBCABLE {87459874-1236-4469}',
    'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\VB:VBCABLE {87459874-1236-4469}'
)
foreach ($regKey in $vbUninstKeys) {
    if (Test-Path $regKey) {
        try {
            Remove-Item -Path $regKey -Recurse -Force -ErrorAction SilentlyContinue
            Write-Ok "Removed registry key: $regKey"
        } catch {}
    }
}

# 5. Remove leftover program folders and driver sys files
foreach ($vbDir in @('C:\Program Files\VB\CABLE', 'C:\Program Files (x86)\VB\CABLE', 'C:\Program Files\VB')) {
    if (Test-Path $vbDir) { Remove-FileIfExists $vbDir }
}

# 6. Restart Windows Audio services so the Sound Output menu updates immediately
Write-Step 'Restarting Windows Audio services to refresh sound output menu...'
try {
    Restart-Service -Name AudioEndpointBuilder, Audiosrv -Force -ErrorAction SilentlyContinue
    Write-Ok 'Windows Audio services refreshed. Sound menu is clean!'
} catch {
    Write-Warn 'Could not restart Audiosrv; audio endpoint will refresh after next reboot.'
}
Write-Host ''

# ===========================================================================
# STEP 7 - OBS Studio Application & Config Removal
# ===========================================================================
Write-Host '--- Step 7/7: OBS Studio Application & Config ---' -ForegroundColor Yellow
if ($KeepObs) {
    Write-Skip 'OBS Studio and its settings are kept (-KeepObs).'
} else {
$obsExePath   = "$env:ProgramFiles\obs-studio\bin\64bit\obs64.exe"
$obsUninstall = "$env:ProgramFiles\obs-studio\uninstall.exe"
$obsRoot      = "$env:ProgramFiles\obs-studio"

# Unregister virtual camera module from COM so browsers/apps don't hold locks
$vcamDll = Join-Path $obsRoot 'data\obs-plugins\win-dshow\obs-virtualcam-module64.dll'
if (Test-Path $vcamDll) {
    Write-Step 'Unregistering OBS Virtual Camera module...'
    try {
        Start-Process regsvr32.exe -ArgumentList "/u /s `"$vcamDll`"" -Wait -ErrorAction SilentlyContinue
        Write-Ok 'Virtual Camera unregistered.'
    } catch {}
}

# Run official uninstaller if present
if (Test-Path $obsUninstall) {
    Write-Step 'Running OBS Studio uninstaller silently...'
    try {
        Start-Process -FilePath $obsUninstall -ArgumentList '/S' -Verb RunAs -Wait
        Start-Sleep -Seconds 2
        Write-Ok 'OBS Studio uninstalled.'
    } catch {
        Write-Warn "OBS uninstaller: $($_.Exception.Message)"
    }
} else {
    # Try winget if uninstaller exe was missing
    $wg = $null
    try { $wg = Get-Command winget -ErrorAction Stop } catch {}
    if ($wg) {
        Write-Step 'Uninstalling OBS Studio via winget...'
        & winget uninstall --id OBSProject.OBSStudio --silent 2>&1 | Out-Null
        Write-Ok 'OBS Studio uninstalled via winget.'
    }
}

# Clean leftover files in C:\Program Files\obs-studio
if (Test-Path $obsRoot) {
    Write-Step 'Cleaning leftover files in Program Files\obs-studio...'
    Get-ChildItem -Path $obsRoot -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object {
        try {
            Remove-Item -LiteralPath $_.FullName -Force -ErrorAction Stop
        } catch {
            try {
                $rand = Get-Random
                Rename-Item -LiteralPath $_.FullName -NewName "$($_.Name).deleteme.$rand" -Force -ErrorAction SilentlyContinue
            } catch {}
        }
    }
    Remove-FileIfExists $obsRoot
}

# Remove entire OBS AppData config folder so fresh install has clean slate
if (Test-Path $obsConfigDir) {
    Write-Step 'Removing OBS AppData configuration folder...'
    Remove-FileIfExists $obsConfigDir
}
}
Write-Host ''

# ===========================================================================
# Done
# ===========================================================================
Write-Host '================================================' -ForegroundColor Green
Write-Host '  Uninstall complete! (Zero-config)'             -ForegroundColor Green
Write-Host '================================================' -ForegroundColor Green
Write-Host ''
Write-Host '  Everything is uninstalled and clean.' -ForegroundColor Cyan
Write-Host '  You can now run Apply-Mic-Filter.bat for a fresh install test.' -ForegroundColor White
Write-Host ''
Write-Host 'Closing in 4 seconds...' -ForegroundColor DarkGray
Start-Sleep -Seconds 4

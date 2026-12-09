<#
.SYNOPSIS
  Updates cached installers in "D:\My Software Collection" to latest versions,
  then installs them one by one. Run as Administrator.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File "D:\My Software Collection\Update-And-Install.ps1"
  powershell -ExecutionPolicy Bypass -File "D:\My Software Collection\Update-And-Install.ps1" -UpdateOnly
  powershell -ExecutionPolicy Bypass -File "D:\My Software Collection\Update-And-Install.ps1" -InstallOnly
#>
param(
  [switch]$UpdateOnly,
  [switch]$InstallOnly,
  [switch]$Yes,    # fully unattended: no prompts, install all pending, no pause at end
  [switch]$Force   # reinstall even if that app is already installed on Windows
)

$ErrorActionPreference = 'Stop'
$SoftwareDir = $PSScriptRoot
if (-not $SoftwareDir) { $SoftwareDir = 'D:\My Software Collection' }

# --- Self-elevate (installers need admin) ---
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
  Write-Warning 'Not running as Administrator. Relaunching elevated...'
  $args = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
  if ($UpdateOnly) { $args += ' -UpdateOnly' }
  if ($InstallOnly) { $args += ' -InstallOnly' }
  if ($Yes) { $args += ' -Yes' }
  if ($Force) { $args += ' -Force' }
  Start-Process powershell -ArgumentList $args -Verb RunAs
  exit
}

if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
  Write-Error 'winget not found. Install "App Installer" from Microsoft Store first.'
}

# --- Architecture detection: x64 / x86 / arm64 / arm ---
# winget download gets --architecture $WingetArch so the right installer
# is fetched whether this PC is x64, ARM64, etc.
$WingetArch = 'x64'
try {
  $osArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()  # x64, x86, arm, arm64
  if ($osArch -match '^(x64|x86|arm|arm64)$') { $WingetArch = $osArch }
} catch {
  if ($env:PROCESSOR_ARCHITECTURE -match 'ARM64') { $WingetArch = 'arm64' }
  elseif ($env:PROCESSOR_ARCHITECTURE -match 'ARM') { $WingetArch = 'arm' }
  elseif ($env:PROCESSOR_ARCHITECTURE -match '86') { $WingetArch = 'x86' }
}
Write-Host ("Detected architecture: {0} (matching installers will be downloaded)" -f $WingetArch) -ForegroundColor DarkGray

# Name | winget Id | file match (upstream name + winget-renamed "Name_Version_...") | version | silent kind
$Apps = @(
  @{ Name='AutoHotkey';          Id='AutoHotkey.AutoHotkey';      Pattern=@('AutoHotkey_*setup.exe','AutoHotkey_*.exe'); InstalledName='AutoHotkey*';        VersionRegex='AutoHotkey_([\d.]+)';      SilentKind='AHK' },
  @{ Name='Everything';          Id='voidtools.Everything';       Pattern=@('Everything-*.*','Everything_*.*'); InstalledName='Everything *'; InstalledExclude='*PowerToys*';                 VersionRegex='Everything-([\d.]+)';                 SilentKind='MSI'  },
  @{ Name='FileConverter';       Id='AdrienAllard.FileConverter'; Pattern=@('FileConverter-*.msi','File Converter_*.msi'); InstalledName='File Converter*';      VersionRegex='FileConverter-([\d.]+)';            SilentKind='MSI'  },
  @{ Name='OpenCode Desktop';    Id='SST.OpenCodeDesktop';        Pattern=@('opencode-desktop-*.exe','OpenCode_*.exe'); InstalledName='OpenCode*';VersionRegex=$null;                               SilentKind='NSIS' },
  @{ Name='PowerToys';           Id='Microsoft.PowerToys';        Pattern=@('PowerToys*Setup-*.exe','PowerToys_*.exe'); InstalledName='PowerToys*'; InstalledExclude='*Everything*';       VersionRegex='-([\d.]+)-x64\.exe$';                SilentKind='BURN' },
  # PowerToys plugin: MUST install after BOTH Everything and PowerToys
  @{ Name='EverythingPowerToys'; Id='lin-ycv.EverythingPowerToys';Pattern=@('EverythingPT-*.exe','EverythingPowerToys_*.exe'); InstalledName=@('EverythingPowerToys*','Everything PowerToys*','EverythingPT*');          VersionRegex='EverythingPT-([\d.]+)';              SilentKind='NSIS' },
  @{ Name='qBittorrent';         Id='qBittorrent.qBittorrent';    Pattern=@('qbittorrent_*_setup.exe','qBittorrent_*.exe'); InstalledName='qBittorrent*';      VersionRegex='qbittorrent_([\d._]+)';    SilentKind='NSIS' },
  @{ Name='VLC media player';    Id='VideoLAN.VLC';              Pattern=@('vlc-*-win64.*','VLC*_*.msi'); InstalledName='VLC media player*';                       VersionRegex='vlc-([\d.]+)';               SilentKind='MSI'  },
  @{ Name='Google Chrome';       Id='Google.Chrome';               Pattern=@('googlechrome*.msi','Google Chrome_*.msi'); InstalledName='Google Chrome*';            VersionRegex=$null;                               SilentKind='MSI'  },
  @{ Name='Telegram Desktop';    Id='Telegram.TelegramDesktop';   Pattern=@('td-setup-*.exe','Telegram Desktop_*.exe'); InstalledName='Telegram Desktop*';      VersionRegex='td-setup-win-x64-([\d.]+)';          SilentKind='INNO' },
  @{ Name='Internet Download Manager'; Id='Tonec.InternetDownloadManager'; Pattern=@('idman*.exe','Internet Download Manager_*.exe'); InstalledName='Internet Download Manager*';        VersionRegex=$null;                               SilentKind='IDM'  },
  @{ Name='Avro Keyboard';       Id='OmicronLab.Avro';            Pattern=@('setup_avrokeyboard_*.exe','Avro Keyboard_*.exe'); InstalledName='Avro Keyboard*';    VersionRegex='setup_avrokeyboard_([\d.]+)';       SilentKind='INNO' },
  # MSIX package: no silent switch exists - Add-AppxPackage IS the silent install.
  # AppxName is checked via Get-AppxPackage because MSIX apps are absent from Add/Remove Programs.
  @{ Name='NanaZip';             Id='M2Team.NanaZip';             Pattern=@('NanaZip_*.msix','NanaZip_*.msixbundle','NanaZip_*.appx'); InstalledName='NanaZip*'; AppxName='NanaZip'; VersionRegex='NanaZip_([\d.]+)'; SilentKind='MSIX' }
)

function Get-InstalledVersion($Id) {
  if (-not $Id) { return $null }
  $out = winget list --id $Id --exact --disable-interactivity --accept-source-agreements 2>$null | Out-String
  # winget list table: Name Id Version ... -> grab version token after the Id
  foreach ($line in ($out -split "`r?`n")) {
    if ($line -match [regex]::Escape($Id) + '\s+(\S+)') { return $Matches[1] }
  }
  return $null
}

function Test-ClassicInstalled($DisplayNamePattern) {
  # Fallback for apps not in winget (e.g. Avro): check Add/Remove Programs registry
  $paths = @(
    'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
  )
  foreach ($p in $paths) {
    try {
      $hit = Get-ItemProperty $p -ErrorAction SilentlyContinue |
        Where-Object { $_.DisplayName -like $DisplayNamePattern } |
        Select-Object -First 1
      if ($hit) { return $hit.DisplayVersion }
    } catch { }
  }
  return $null
}

function Find-ArpVersion($NamePatterns, $ExcludePattern) {
  # Add/Remove-Programs registry check: catches apps installed outside winget
  # (manual Chrome setup, old Avro install, etc.) that `winget list` misses.
  $paths = @(
    'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
  )
  foreach ($pat in @($NamePatterns)) {
    if (-not $pat) { continue }
    foreach ($p in $paths) {
      try {
        $hit = Get-ItemProperty $p -ErrorAction SilentlyContinue |
          Where-Object { $_.DisplayName -like $pat -and (-not $ExcludePattern -or ($_.DisplayName -notlike $ExcludePattern)) } |
          Select-Object -First 1
        if ($hit -and $hit.DisplayVersion) { return $hit.DisplayVersion }
        if ($hit) { return 'installed' }
      } catch { }
    }
  }
  return $null
}

function Test-AppInstalled($App) {
  # Dual check: winget database first, ARP registry as fallback. $null = not installed.
  if ($Force) { return $null }
  if ($App.Id) {
    $v = Get-InstalledVersion $App.Id
    if ($v) { return $v }
  }
  # MSIX apps are invisible to Add/Remove Programs, so ask AppX directly.
  if ($App.AppxName) {
    $ax = Get-AppxPackage -Name ("*" + $App.AppxName + "*") -ErrorAction SilentlyContinue |
      Where-Object { $_.Name -like ("*" + $App.AppxName + "*") } | Select-Object -First 1
    if ($ax) { return $ax.Version }
  }
  if ($App.InstalledName) {
    $v2 = Find-ArpVersion $App.InstalledName $App.InstalledExclude
    if ($v2) { return $v2 }
  }
  return $null
}

# Microsoft Store apps: no installer file exists, so nothing is downloaded or kept.
# Installed/upgraded directly via winget; further updates come from the Store itself.
$StoreApps = @(
  @{ Name='WhatsApp'; Id='9NKSQGP7F2NH' }
)

function Test-StoreInstalled($Id) {
  $out = winget list --id $Id --exact --source msstore --disable-interactivity --accept-source-agreements 2>$null | Out-String
  foreach ($line in ($out -split "`r?`n")) {
    if ($line -match [regex]::Escape($Id) + '\s+(\S+)') { return $Matches[1] }
  }
  return $null
}

function Install-StoreApp($App) {
  Write-Host ("--- Installing {0} from Microsoft Store [{1}] ---" -f $App.Name, $App.Id) -ForegroundColor Cyan
  winget install --id $App.Id --exact --source msstore --silent --disable-interactivity --accept-source-agreements --accept-package-agreements
  $v = Test-StoreInstalled $App.Id
  if ($v) {
    Write-Host ("[DONE] {0} ({1})" -f $App.Name, $v) -ForegroundColor Green
    return $true
  }
  Write-Host ("[FAIL] {0}: open Microsoft Store and install it manually." -f $App.Name) -ForegroundColor Red
  return $false
}

function Get-WingetLatestVersion($Id) {
  $out = winget show --id $Id --exact --disable-interactivity --accept-source-agreements 2>$null | Out-String
  if ($out -match '(?m)^Version:\s*(\S+)') { return $Matches[1] }
  return $null
}

$InstallerExts = @('.exe','.msi','.msix','.msixbundle','.appx','.appxbundle')

function Get-LocalFile($Pattern) {
  $files = foreach ($p in @($Pattern)) {
    Get-ChildItem -Path $SoftwareDir -File -Filter $p -ErrorAction SilentlyContinue
  }
  $files | Where-Object { $InstallerExts -contains $_.Extension.ToLowerInvariant() } |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
}

function Remove-LocalFiles($Pattern, $ExcludePath) {
  # Retires stale installers matching $Pattern, sparing $ExcludePath (the file we
  # just placed). Delete-then-copy used to run unprotected: a transient lock from
  # SearchIndexer/Defender/Explorer threw under $ErrorActionPreference='Stop' and
  # aborted Update-OneApp before the copy AND before temp cleanup, stranding the
  # new download in %TEMP%. A locked file is now reported and skipped instead.
  foreach ($p in @($Pattern)) {
    $targets = Get-ChildItem -Path $SoftwareDir -File -Filter $p -ErrorAction SilentlyContinue |
      Where-Object { -not $ExcludePath -or $_.FullName -ne $ExcludePath }
    foreach ($t in @($targets)) {
      try { Remove-Item -LiteralPath $t.FullName -Force -ErrorAction Stop }
      catch { Write-Host ("[..] kept for now (locked by another process): {0}" -f $t.Name) -ForegroundColor Yellow }
    }
  }
}

function Find-DownloadedInstaller($Dir) {
  # Top-level only (ignores Dependencies/ subfolder), installer files only (ignores .yaml sidecars)
  Get-ChildItem -Path $Dir -File -ErrorAction SilentlyContinue |
    Where-Object { $InstallerExts -contains $_.Extension.ToLowerInvariant() } |
    Sort-Object Length -Descending | Select-Object -First 1
}

function Get-VersionFromName($FileName, $Regex) {
  if ($Regex -and ($FileName -match $Regex)) {
    $v = ($Matches[1] -replace '_','.').TrimEnd('.')
    if ($v) { return $v }
  }
  # Fallback for winget-renamed files ("Name_1.2.3_Scope_Arch_Type_Locale.ext")
  if ($FileName -match '(\d+(?:\.\d+)+)') { return $Matches[1] }
  return $null
}

function Normalize-Version($V) {
  # "2.2.0" -> "2.2" so MSI metadata (2.2.0) compares equal to winget (2.2)
  $parts = ($V -replace '_','.') -split '\.'
  while ($parts.Count -gt 2 -and $parts[-1] -match '^0+$') { $parts = $parts[0..($parts.Count - 2)] }
  return ($parts -join '.')
}

function Compare-Versions($Local, $Latest) {
  # 0 = equal, positive = local is newer (never downgrade), negative = update available
  $a = Normalize-Version $Local
  $b = Normalize-Version $Latest
  try {
    return ([version]$a).CompareTo([version]$b)
  } catch { }
  if ($a -eq $b) { return 0 }
  return -1
}

function Get-MsiProductVersion($Path) {
  # Authoritative version straight from the MSI database (not the filename).
  try {
    $inv = New-Object -ComObject WindowsInstaller.Installer
    $db = $inv.OpenDatabase($Path, 0)
    $view = $db.OpenView("SELECT Value FROM Property WHERE Property='ProductVersion'")
    [void]$view.Execute()
    $rec = $view.Fetch()
    $ver = [string]$rec.StringData(1)
    [void]$view.Close()
    return $ver
  } catch { return $null }
}

function Get-LocalVersion($File, $Regex) {
  # MSI files: trust the embedded ProductVersion, not the filename.
  # EXE files: filename is the only signal (installer stubs report bogus versions,
  # e.g. opencode's exe claims 2.0.11) — so never rename installer files.
  if ($File.Extension -ieq '.msi') {
    $v = Get-MsiProductVersion $File.FullName
    if ($v) { return $v }
  }
  return (Get-VersionFromName $File.Name $Regex)
}

function Update-OneApp($App) {
  $local = Get-LocalFile $App.Pattern
  $localVer = if ($local) { Get-LocalVersion $local $App.VersionRegex } else { $null }

  $latest = Get-WingetLatestVersion $App.Id
  if (-not $latest) {
    Write-Host ("[--] {0}: could not query winget version, keeping local file." -f $App.Name) -ForegroundColor Yellow
    return $local
  }
  $latestNorm = $latest -replace '_','.'
  if ($local -and $localVer) {
    $cmp = Compare-Versions $localVer $latestNorm
    if ($cmp -ge 0) {
      if ($cmp -eq 0) {
        Write-Host ("[OK] {0} {1} is up to date." -f $App.Name, $localVer) -ForegroundColor Green
      } else {
        Write-Host ("[OK] {0} local {1} is NEWER than winget {2}, keeping local file." -f $App.Name, $localVer, $latestNorm) -ForegroundColor Green
      }
      return $local
    }
  }

  $localDesc = if ($local) { '{0} ({1})' -f $local.Name, $localVer } else { '(missing)' }
  Write-Host ("[DL] {0}: local={1} -> latest={2}. Downloading..." -f $App.Name, $localDesc, $latest) -ForegroundColor Cyan
  $tmp = Join-Path ([IO.Path]::GetTempPath()) ('dl_' + ($App.Name -replace '[^\w]','_'))
  New-Item -ItemType Directory -Force -Path $tmp | Out-Null
  Remove-Item (Join-Path $tmp '*') -Force -Recurse -ErrorAction SilentlyContinue

  # Pass 1: requested architecture. Pass 2 (fallback): winget default,
  # for packages that only publish x86 installers (Avro, IDM).
  # winget's stdout must NOT enter the pipeline: this function returns a FileInfo,
  # and native output would otherwise join it (breaking callers that assign the result).
  $dl = $null
  foreach ($arch in @($WingetArch, $null)) {
    if ($arch) {
      $out = winget download --id $App.Id --exact --architecture $arch --download-directory $tmp --disable-interactivity --accept-source-agreements --accept-package-agreements --skip-dependencies
    } else {
      $out = winget download --id $App.Id --exact --download-directory $tmp --disable-interactivity --accept-source-agreements --accept-package-agreements --skip-dependencies
    }
    foreach ($line in @($out)) { if ($line) { Write-Host $line } }
    $dl = Find-DownloadedInstaller $tmp
    if ($dl) { break }
    if ($arch) { Write-Host ("[..] {0}: no {1} installer, retrying with winget default..." -f $App.Name, $arch) -ForegroundColor DarkGray }
  }
  if (-not $dl) {
    Write-Host ("[FAIL] {0}: winget download produced no installer (kept local file)." -f $App.Name) -ForegroundColor Red
    return $local
  }
  # Copy the new file into place FIRST, then retire the old ones.
  # Order matters: deleting first meant one locked stale file killed the whole
  # update before the download ever reached the folder.
  $dest = Join-Path $SoftwareDir $dl.Name
  Copy-Item $dl.FullName $dest -Force
  Remove-LocalFiles $App.Pattern $dest
  Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
  Write-Host ("[NEW] {0} saved as {1}" -f $App.Name, $dl.Name) -ForegroundColor Green
  return (Get-Item $dest)
}

function Install-OneApp($App) {
  # Skip anything already installed on this Windows (unless -Force).
  # Dual check inside: winget database + Add/Remove Programs registry.
  $alreadyVer = Test-AppInstalled $App
  if ($alreadyVer) {
    Write-Host ("[SKIP] {0} already installed ({1}). Use -Force to reinstall." -f $App.Name, $alreadyVer) -ForegroundColor Yellow
    return $false
  }

  $file = Get-LocalFile $App.Pattern
  if (-not $file -and $App.Id) {
    # Installer absent (Phase 1 was skipped via -InstallOnly, or its download failed).
    # Fetch it now instead of failing: one round-trip beats a manual retry later.
    Write-Host ("[..] {0}: installer not in folder, downloading it now..." -f $App.Name) -ForegroundColor DarkGray
    try { $file = Update-OneApp $App } catch { Write-Host ("      {0}" -f $_.Exception.Message) -ForegroundColor DarkYellow }
    if (-not $file -or -not (Test-Path -LiteralPath $file.FullName)) { $file = Get-LocalFile $App.Pattern }
  }
  if (-not $file) { Write-Host ("[SKIP] {0}: installer not found." -f $App.Name) -ForegroundColor Yellow; return $false }

  Write-Host ("--- Installing {0} [{1}] ---" -f $App.Name, $file.Name) -ForegroundColor Cyan

  if ($App.SilentKind -eq 'MSIX') {
    # MSIX has no silent switch: Add-AppxPackage IS the install, and it throws
    # instead of returning an exit code. Unblocking first avoids 0x80073CF9 when
    # the file was copied over from another machine with Zone.Identifier intact.
    $code = 1
    try {
      Unblock-File -Path $file.FullName -ErrorAction SilentlyContinue
      Add-AppxPackage -Path $file.FullName -ErrorAction Stop
      $code = 0
    } catch {
      $msg = ($_.Exception.Message -replace '\s+',' ').Trim()
      if ($msg -match 'higher version of this package is already installed') {
        $code = 0   # goal state already reached (newer build present)
      } elseif ($msg -match '0x80073CF0|0x80073CFB|0x80073CF3|0x80073D02|dependency|dependencies') {
        # Deployment/dependency trouble: let winget resolve it (it stages deps itself).
        Write-Host ("[..] {0}: Add-AppxPackage failed, retrying via winget..." -f $App.Name) -ForegroundColor DarkGray
        winget install --id $App.Id --exact --silent --disable-interactivity --accept-source-agreements --accept-package-agreements
        $code = $LASTEXITCODE
      } else {
        Write-Host ("      {0}" -f $msg) -ForegroundColor DarkYellow
      }
    }
  } elseif ($file.Extension -ieq '.msi' -or $App.SilentKind -eq 'MSI') {
    $p = Start-Process msiexec.exe -ArgumentList "/i `"$($file.FullName)`" /qn /norestart" -Wait -PassThru
    $code = $p.ExitCode
  } else {
    $silentArgs = switch ($App.SilentKind) {
      'NSIS' { '/S' }
      'INNO' { '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-' }
      'BURN' { '/install /passive /norestart' }
      'IDM'  { '/SKIPDLG' }
      # AutoHotkey's installer is a custom AHK script, NOT NSIS: it rejects /S (exit=1).
      # /silent confirmed by the winget manifest and Chocolatey's autohotkey.install package.
      'AHK'  { '/silent' }
      default { '/S' }
    }
    $p = Start-Process -FilePath $file.FullName -ArgumentList $silentArgs -Wait -PassThru
    $code = $p.ExitCode
  }
  if ($code -eq 0 -or $code -eq 3010) {
    Write-Host ("[DONE] {0} exit={1}" -f $App.Name, $code) -ForegroundColor Green
    return $true
  } else {
    Write-Host ("[FAIL] {0} exit={1}. Re-run manually: {2}" -f $App.Name, $code, $file.FullName) -ForegroundColor Red
    return $false
  }
}

# ---------- MAIN ----------
# Everything is logged to Update-And-Install.log next to this script.
$logFile = Join-Path $SoftwareDir 'Update-And-Install.log'
try { Start-Transcript -Path $logFile -Append | Out-Null } catch { }
try {
if (-not $InstallOnly) {
  Write-Host "`n=== Phase 1: checking for updates (winget) ===" -ForegroundColor White
  $stale = Get-ChildItem -Path $SoftwareDir -File -Filter '*.yaml' -ErrorAction SilentlyContinue
  if ($stale) { $stale | Remove-Item -Force; Write-Host ("Cleaned {0} stale .yaml sidecar file(s) from previous run." -f $stale.Count) -ForegroundColor DarkGray }
  # Sweep staging dirs orphaned by a previous run that died mid-download.
  $orphanTmp = Get-ChildItem -Path ([IO.Path]::GetTempPath()) -Directory -Filter 'dl_*' -ErrorAction SilentlyContinue
  if ($orphanTmp) {
    $freed = 0
    foreach ($o in $orphanTmp) {
      $freed += (Get-ChildItem $o.FullName -Recurse -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
      Remove-Item $o.FullName -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Host ("Cleaned {0} leftover download folder(s) from %TEMP% ({1} MB freed)." -f $orphanTmp.Count, [int]($freed/1MB)) -ForegroundColor DarkGray
  }
  winget source update --disable-interactivity | Out-Null
  foreach ($a in $Apps) {
    try { Update-OneApp $a | Out-Null } catch { Write-Host ("[ERR] {0}: {1}" -f $a.Name, $_.Exception.Message) -ForegroundColor Red }
  }
  if ($StoreApps.Count) {
    Write-Host "`nMicrosoft Store apps (no file to keep, Store updates them automatically):" -ForegroundColor White
    foreach ($s in $StoreApps) {
      $sv = Test-StoreInstalled $s.Id
      if ($sv) { Write-Host ("[OK] {0} {1} installed (Store)." -f $s.Name, $sv) -ForegroundColor Green }
      else { Write-Host ("[..] {0} not installed, will offer it in Phase 2." -f $s.Name) -ForegroundColor Yellow }
    }
  }
}

if (-not $UpdateOnly) {
  Write-Host "`n=== Phase 2: checking installed apps ===" -ForegroundColor White
  Write-Host 'Already-installed apps are skipped automatically. Use -Force to reinstall them.' -ForegroundColor DarkGray

  # Figure out WHAT needs installing first, show the list, then ask consent.
  $pending = @()
  $already = @()
  $n = 0
  $totalCheck = $Apps.Count + $StoreApps.Count
  foreach ($a in $Apps) {
    $n++
    Write-Progress -Activity 'Checking installed apps' -Status ("{0}/{1}: {2}" -f $n, $totalCheck, $a.Name) -PercentComplete ([int]($n*100/$totalCheck))
    $installedVer = Test-AppInstalled $a
    if ($installedVer) {
      Write-Host ("[..] {0}: installed ({1})" -f $a.Name, $installedVer) -ForegroundColor DarkGray
      $already += ('{0} ({1})' -f $a.Name, $installedVer)
    } else {
      Write-Host ("[..] {0}: NOT installed" -f $a.Name) -ForegroundColor Yellow
      $f = Get-LocalFile $a.Pattern
      $pending += [pscustomobject]@{ App = $a; File = if ($f) { $f.Name } else { '(installer missing!)' } }
    }
  }
  foreach ($s in $StoreApps) {
    $n++
    Write-Progress -Activity 'Checking installed apps' -Status ("{0}/{1}: {2} (Store)" -f $n, $totalCheck, $s.Name) -PercentComplete ([int]($n*100/$totalCheck))
    $installedVer = if ($Force) { $null } else { Test-StoreInstalled $s.Id }
    if ($installedVer) {
      Write-Host ("[..] {0}: installed ({1}) [Store]" -f $s.Name, $installedVer) -ForegroundColor DarkGray
      $already += ('{0} ({1}) [Store]' -f $s.Name, $installedVer)
    } else {
      Write-Host ("[..] {0}: NOT installed [Store]" -f $s.Name) -ForegroundColor Yellow
      $pending += [pscustomobject]@{ App = $s; File = 'Microsoft Store'; Store = $true }
    }
  }
  Write-Progress -Activity 'Checking installed apps' -Completed

  if ($already.Count) {
    Write-Host ("`nAlready installed, will skip ({0}):" -f $already.Count) -ForegroundColor DarkGray
    $already | ForEach-Object { Write-Host ("  - {0}" -f $_) -ForegroundColor DarkGray }
  }
  if (-not $pending.Count) {
    Write-Host "`nNothing to install. All done." -ForegroundColor Green
  } else {
  Write-Host ("`nNeeds install ({0}):" -f $pending.Count) -ForegroundColor Cyan
  $n = 0; foreach ($p in $pending) { $n++; Write-Host ("  {0}. {1}  [{2}]" -f $n, $p.App.Name, $p.File) -ForegroundColor Cyan }

  $appWord = if ($pending.Count -eq 1) { 'this 1 app' } else { 'these {0} apps' -f $pending.Count }
  $proceed = $Yes
  if (-not $Yes) {
    $go = Read-Host ("`nInstall {0} one by one? [Y]es / [N]o" -f $appWord)
    $proceed = $go -match '^(y|yes|)$'
  }
  if (-not $proceed) {
    Write-Host 'Stopped before installing. Files are updated in place.'
  } else {
  Write-Host ("`n=== Installing {0} one by one ===" -f $appWord) -ForegroundColor White
  $okCount = 0; $failList = @()
  $i = 0
  foreach ($p in $pending) {
    $i++
    Write-Progress -Activity 'Installing apps' -Status ("{0}/{1}: {2}" -f $i, $pending.Count, $p.App.Name) -PercentComplete ([int]($i*100/$pending.Count))
    try {
      if ($p.Store) { $r = Install-StoreApp $p.App } else { $r = Install-OneApp $p.App }
      if ($r) { $okCount++ } else { $failList += $p.App.Name }
    } catch { Write-Host $_ -ForegroundColor Red; $failList += $p.App.Name; break }
  }
  Write-Progress -Activity 'Installing apps' -Completed
  Write-Host ("`nResult: {0} installed, {1} failed." -f $okCount, $failList.Count) -ForegroundColor $(if ($failList.Count) { 'Yellow' } else { 'Green' })
  if ($failList.Count) { $failList | ForEach-Object { Write-Host ("  FAILED: {0}" -f $_) -ForegroundColor Red } }
  Write-Host "`nAll done." -ForegroundColor Green
  Write-Host @'

Manual steps the script cannot do silently:
 1. PowerToys Run + Everything: open PowerToys Settings -> PowerToys Run,
    enable the Everything plugin (needs Everything running).
 2. IDM + Chrome: open Chrome -> Extensions, enable "IDM Integration Module".
 3. Avro Keyboard: right-click taskbar language icon -> switch to Avro
    (Top bar / ENG-BN toggle) and set as default if you want.
 4. Telegram / qBittorrent / OpenCode: sign in on first launch.
 5. NanaZip: its Windows 11 context menu (Extract to..., etc.) is registered by
    the package itself - no setting needed. If it is missing after install,
    restart File Explorer (Task Manager -> Windows Explorer -> Restart).
    First launch must be online so Windows can acquire its license.
'@
  }  # one Y installs everything pending, no more per-app prompts
  }  # something pending
}  # Phase 2
} finally {
  try { Stop-Transcript | Out-Null } catch { }
}
# Pause so the window stays when double-clicked. -Yes = fully unattended, closes by itself.
if (-not $Yes) { Read-Host 'Press Enter to close this window' | Out-Null }

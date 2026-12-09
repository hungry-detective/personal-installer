#Requires -Version 5.1
# Verify-TDR-Live.ps1
# Checks the LIVE (runtime) chunk_data of the 3 TDR plugins on Mic/Aux against
# the reference chunk_data stored in the Back Office scene file, using the same
# semantic comparison as Open-Paste-TDR-Plugins.ps1.
#
# Exit codes:
#   0  all 3 plugins match reference
#   1  at least one plugin mismatches
#   2  OBS not reachable / filters not found (retry later)

[CmdletBinding()]
param(
    [string]$SourceName = "Mic/Aux",
    [int]$Port = 4455,
    [string]$Password = ''
)

$ErrorActionPreference = 'Stop'
$ToolDir = $PSScriptRoot
$Helper = Join-Path $ToolDir 'Invoke-OBSRequest.ps1'

if (-not $Password) {
    $wsConfig = Join-Path $env:APPDATA 'obs-studio\plugin_config\obs-websocket\config.json'
    if (Test-Path -LiteralPath $wsConfig) {
        try {
            $cfg = Get-Content -LiteralPath $wsConfig -Raw | ConvertFrom-Json
            if ($cfg.server_password) { $Password = [string]$cfg.server_password }
            if ($cfg.server_port)     { $Port = [int]$cfg.server_port }
        } catch {}
    }
    # $Password stays '' if OBS has no password set (unauthenticated connection).
}

function Invoke-OBS {
    param([string]$RequestType, [hashtable]$DataKV)
    $jsonFile = Join-Path $env:TEMP ("obsreq_" + [guid]::NewGuid().ToString('N') + ".json")
    $DataKV | ConvertTo-Json -Depth 10 -Compress | Set-Content $jsonFile -Encoding UTF8
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $out = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $Helper -RequestType $RequestType -RequestDataFile $jsonFile -Port $Port -Password $Password 2>&1 | Out-String
    $childExit = $LASTEXITCODE
    $ErrorActionPreference = $prev
    Remove-Item $jsonFile -ErrorAction SilentlyContinue
    if ($childExit -ne 0) { throw "OBS request '$RequestType' failed (exit $childExit): $out" }
    if ($out -match 'result=False') { throw "OBS request '$RequestType' failed: $out" }
    $start = $out.IndexOf('{')
    $end = $out.LastIndexOf('}')
    if ($start -ge 0 -and $end -gt $start) {
        try { return $out.Substring($start, $end - $start + 1) | ConvertFrom-Json } catch {}
    }
    return $out
}

function Get-ChunkParams([string]$Base64Chunk) {
    $bytes = [Convert]::FromBase64String($Base64Chunk)
    $xml = [System.Text.Encoding]::UTF8.GetString($bytes)
    $lt = $xml.IndexOf('<')
    if ($lt -ge 0) { $xml = $xml.Substring($lt) }
    $h = @{}
    foreach ($m in [regex]::Matches($xml, '(?<n>[a-zA-Z0-9_]+)\s*=\s*"(?<v>[^"]*)"')) {
        $h[$m.Groups['n'].Value] = $m.Groups['v'].Value
    }
    return $h
}

$script:enumMaps = @{
    'Bell' = '1'; 'High S' = '2'; 'Pink' = '0'
    'Precise' = '1'; 'Full' = '0'
    'Stereo' = '1'; 'Mono' = '0'
    'German' = '2'; 'Deep' = '3'; 'Shelf' = '0'
    '24dB/oct' = '2'; '3dB/oct' = '1'
    'Dry Mix' = '0'; 'Gain Reduction' = '0'; 'Analyzer: Out' = '1'
    'INT SC' = '0'; 'Dynamic' = '0'
}

function Compare-ChunkParams {
    param($RefParams, $LiveParams)
    $diffs = @()
    foreach ($k in $RefParams.Keys) {
        if (-not $LiveParams.ContainsKey($k)) { continue }
        $rv = $RefParams[$k]; $lv = $LiveParams[$k]
        if ($rv -eq $lv) { continue }
        $rnum = 0.0; $lnum = 0.0
        $ra = [double]::TryParse($rv, [ref]$rnum); $la = [double]::TryParse($lv, [ref]$lnum)
        if ($ra -and $la -and [Math]::Abs($rnum - $lnum) -lt 0.001) { continue }
        $mapBool = @{ 'on' = '1'; 'off' = '0' }
        $rbl = if ($mapBool.ContainsKey($rv.ToLower())) { $mapBool[$rv.ToLower()] } else { $null }
        $lbl = if ($mapBool.ContainsKey($lv.ToLower())) { $mapBool[$lv.ToLower()] } else { $null }
        if ($rbl) { if ($la -and [double]::Parse($rbl) -eq $lnum) { continue } elseif ($lv -eq $rbl) { continue } }
        if (-not $rbl -and $lbl) { if ($ra -and [double]::Parse($lbl) -eq $rnum) { continue } elseif ($rv -eq $lbl) { continue } }
        if ($k -match 'mix|dry' -and $rv.ToLower() -eq 'off' -and $la -and $lnum -lt -50) { continue }
        if ($k -match 'mix|dry' -and $lv.ToLower() -eq 'off' -and $ra -and $rnum -lt -50) { continue }
        $mappedR = $script:enumMaps[$rv]; $mappedL = $script:enumMaps[$lv]
        $ok = $false
        if ($mappedR) { if ($la -and [double]::Parse($mappedR) -eq $lnum) { $ok = $true } elseif ($lv -eq $mappedR) { $ok = $true } }
        if (-not $ok -and $mappedL) { if ($ra -and [double]::Parse($mappedL) -eq $rnum) { $ok = $true } elseif ($rv -eq $mappedL) { $ok = $true } }
        if ($ok) { continue }
        $diffs += "$k : ref='$rv' live='$lv'"
    }
    return $diffs
}

# ---- Reference chunks from the current (corrected) scene file ----
$scenePath = Join-Path $env:APPDATA 'obs-studio\basic\scenes\Back Office.json'
if (-not (Test-Path -LiteralPath $scenePath)) {
    Write-Host "Scene file not found: $scenePath" -ForegroundColor Red
    exit 2
}
$sceneJson = Get-Content -LiteralPath $scenePath -Raw | ConvertFrom-Json
$mic = $null
if ($sceneJson.PSObject.Properties[$SourceName]) { $mic = $sceneJson.$SourceName }
if (-not $mic) {
    foreach ($key in @('AuxAudioDevice1', 'DesktopAudioDevice1')) {
        if ($sceneJson.PSObject.Properties[$key] -and $sceneJson.$key.name -eq $SourceName) {
            $mic = $sceneJson.$key; break
        }
    }
}
# OBS-native layout: the filter-bearing source lives in the 'sources' array
# (top-level AuxAudioDevice1 is only a device reference without filters).
if (-not $mic) {
    foreach ($src in @($sceneJson.sources)) {
        if ($null -eq $src) { continue }
        $srcName = $null; $srcId = $null
        foreach ($p in $src.PSObject.Properties) {
            if ($p.Name -eq 'name') { $srcName = $p.Value }
            if ($p.Name -eq 'id')   { $srcId   = $p.Value }
        }
        if ($srcName -eq $SourceName -or $srcId -eq 'wasapi_input_capture') {
            $mic = $src; break
        }
    }
}
if (-not $mic) {
    Write-Host "Source '$SourceName' not found in scene file" -ForegroundColor Red
    exit 2
}

$targets = @('TDR Nova', 'TDR Kotelnikov', 'TDR VOS SlickEQ')

# ---- Quick reachability probe ----
try {
    $null = Invoke-OBS -RequestType 'GetVersion' -DataKV @{ }
} catch {
    Write-Host "OBS WebSocket not reachable yet ($($_.Exception.Message))" -ForegroundColor Yellow
    exit 2
}

$okCount = 0; $failCount = 0
foreach ($fname in $targets) {
    $sceneChunk = @($mic.filters | Where-Object { $_.name -eq $fname })[0].settings.chunk_data
    try {
        $liveResp = Invoke-OBS -RequestType 'GetSourceFilter' -DataKV @{ sourceName = $SourceName; filterName = $fname }
        $live = if ($liveResp -is [pscustomobject]) { $liveResp } else { $null }
    } catch {
        Write-Host "  $fname : could not query live chunk ($($_.Exception.Message))" -ForegroundColor Yellow
        $failCount++
        continue
    }
    $liveChunk = if ($live) { $live.filterSettings.chunk_data } else { $null }
    $len = if ($liveChunk) { $liveChunk.Length } else { 0 }
    $diffs = @()
    if ($liveChunk -and $sceneChunk) {
        $diffs = @(Compare-ChunkParams (Get-ChunkParams $sceneChunk) (Get-ChunkParams $liveChunk))
    } else {
        $refLen = 0; if ($sceneChunk) { $refLen = $sceneChunk.Length }
        $diffs = @("(missing chunk: live='$len' ref='$refLen')")
    }
    if (@($diffs).Count -eq 0) {
        Write-Host "  $fname : [OK] live chunk len=$len matches reference" -ForegroundColor Green
        $okCount++
    } else {
        Write-Host "  $fname : [MISMATCH] live chunk len=$len ($(@($diffs).Count) diff(s))" -ForegroundColor Red
        $diffs | Select-Object -First 6 | ForEach-Object { Write-Host "      $_" -ForegroundColor Red }
        $failCount++
    }
}

if ($failCount -eq 0) {
    Write-Host "RESULT: OK" -ForegroundColor Green
    exit 0
} else {
    Write-Host "RESULT: MISMATCH ($okCount ok / $failCount fail)" -ForegroundColor Red
    exit 1
}
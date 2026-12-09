#Requires -Version 5.1
# Apply-Installer-ChunkData.ps1
# Force the live scene file to use the (cleaned) chunk_data from the
# installer. This bypasses any regex / string-find issues.

$ErrorActionPreference = 'Stop'
$installerPath = Join-Path $PSScriptRoot 'Apply-Mic-Filter.ps1'
$newScenePath  = Join-Path $env:APPDATA 'obs-studio\basic\scenes\Back Office.json'
$oldScenePath  = Join-Path $env:APPDATA 'obs-studio\basic\scenes\Back Office (Old).json'

$installerContent = Get-Content -LiteralPath $installerPath -Raw

# Map plugin display name to installer variable base
$plugins = @{
    'TDR Kotelnikov'  = 'Kotelnikov'
    'TDR Nova'        = 'Nova'
    'TDR VOS SlickEQ' = 'SlickEq'
}
$scenes = @{
    'TDR Kotelnikov'  = @($newScenePath)
    'TDR Nova'        = @($newScenePath)
    'TDR VOS SlickEQ' = @($newScenePath, $oldScenePath)
}

function Write-Utf8NoBom {
    param([string]$Path, [string]$Content)
    $item = Get-Item -LiteralPath $Path -ErrorAction SilentlyContinue
    if ($item -and $item.IsReadOnly) { $item.IsReadOnly = $false }
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Content, $utf8NoBom)
}

function Get-JsonProperty {
    # Strict-mode-safe property reader (also handles OBS-native scene files):
    # returns $null instead of throwing when the property does not exist.
    param([object]$Obj, [string]$Name)
    if ($null -eq $Obj) { return $null }
    foreach ($p in $Obj.PSObject.Properties) {
        if ($p.Name -eq $Name) { return $p.Value }
    }
    return $null
}

function Get-MicFilters {
    # Locates the filter list of the Mic/Aux source in a parsed scene JSON.
    # Supports both the tool's top-level 'AuxAudioDevice1' layout (a full
    # source object with 'filters') and OBS's native layout (top-level
    # 'AuxAudioDevice1' is only a device reference; the real filter-bearing
    # source is a 'wasapi_input_capture' entry in the 'sources' array).
    param([object]$json)

    $aux     = Get-JsonProperty $json 'AuxAudioDevice1'
    $filters = Get-JsonProperty $aux 'filters'
    if ($null -ne $filters) { return $filters }

    $sources = Get-JsonProperty $json 'sources'
    if ($null -ne $sources) {
        foreach ($src in $sources) {
            $name = Get-JsonProperty $src 'name'
            $id   = Get-JsonProperty $src 'id'
            if ($name -eq 'Mic/Aux' -or $id -eq 'wasapi_input_capture') {
                $srcFilters = Get-JsonProperty $src 'filters'
                if ($null -ne $srcFilters) { return $srcFilters }
            }
        }
    }
    return $null
}

$updated = 0
foreach ($displayName in $plugins.Keys) {
    $varBase = $plugins[$displayName]
    $dataVar = '$' + $varBase + 'ChunkData'
    $hashVar = '$' + $varBase + 'ChunkHash'
    $dataMatch = [regex]::Match($installerContent, [regex]::Escape($dataVar) + "\s*=\s*'([^']+)'")
    $hashMatch = [regex]::Match($installerContent, [regex]::Escape($hashVar) + "\s*=\s*'([^']+)'")
    if (-not $dataMatch.Success -or -not $hashMatch.Success) {
        Write-Host "  Could not find $displayName in installer" -ForegroundColor Yellow
        continue
    }
    $newData = $dataMatch.Groups[1].Value
    $newHash = $hashMatch.Groups[1].Value
    Write-Host "  Installer $displayName : data=$($newData.Length) hash=$($newHash.Substring(0,16))"

    foreach ($scenePath in $scenes[$displayName]) {
        if (-not (Test-Path $scenePath)) {
            Write-Host "  Scene not found: $scenePath" -ForegroundColor Yellow
            continue
        }
        $json = Get-Content -LiteralPath $scenePath -Raw | ConvertFrom-Json
        $changed = $false
        foreach ($f in @(Get-MicFilters $json)) {
            if ($f.id -ne 'vst_filter') { continue }
            if ($f.name -ne $displayName) { continue }
            if ($f.settings.chunk_data -ne $newData) {
                Write-Host ('    Updating chunk_data in ' + (Split-Path $scenePath -Leaf))
                $f.settings.chunk_data = $newData
                $f.settings.chunk_hash = $newHash
                $changed = $true
                $updated++
            }
            if ($f.settings.chunk_hash -ne $newHash) {
                $f.settings.chunk_hash = $newHash
                $changed = $true
            }
        }
        if ($changed) {
            Write-Utf8NoBom -Path $scenePath -Content ($json | ConvertTo-Json -Depth 30)
        }
    }
}

Write-Host ""
Write-Host "Done. $updated chunk_data value(s) updated in live scene files." -ForegroundColor Green

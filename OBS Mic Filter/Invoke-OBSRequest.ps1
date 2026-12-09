param(
    [Parameter(Mandatory = $true)][string]$RequestType,
    [string]$RequestDataJson,
    [string]$RequestDataFile,
    [int]$Port = 4455,
    [string]$Password = '',
    [switch]$ListRequests
)

$ErrorActionPreference = 'Stop'

# Resolve the WebSocket port and password from OBS's own config automatically.
# This ensures the script works on any PC without manual configuration:
#   - OBS stores its WebSocket password in plugin_config\obs-websocket\config.json
#   - If authentication is disabled in OBS (server_enabled=false or password empty),
#     we connect unauthenticated, which is fine for local-only use.
#   - Never fall back to a hardcoded password - that would break on other users' PCs.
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

# ---------- sha256 helper (base64, matches obs-websocket server) ----------
function Get-SHA256Hex([string]$InputValue) {
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($InputValue)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    return [Convert]::ToBase64String($sha.ComputeHash($bytes))
}

# ---------- connect (retry: OBS WebSocket may still be starting up) ----------
$ct = [System.Threading.CancellationToken]::None
$connected = $false
$lastError = ''
for ($attempt = 1; $attempt -le 60; $attempt++) {
    try {
        $ws = New-Object System.Net.WebSockets.ClientWebSocket
        $ws.ConnectAsync([Uri]"ws://localhost:$Port", $ct).Wait()
        $connected = $true
        break
    } catch {
        $lastError = $_.Exception.InnerException.Message
        if ($attempt -ge 60) {
            Write-Host "ERROR: Could not connect to OBS WebSocket on port $Port after 60 attempts." -ForegroundColor Red
            Write-Host "Last error: $lastError" -ForegroundColor Red
            exit 1
        }
        Start-Sleep -Milliseconds 500
    }
}
if (-not $connected) { exit 1 }

function Receive-Json {
    $buffer = New-Object byte[] 131072
    $mem = New-Object System.IO.MemoryStream
    try {
        do {
            $seg = [System.ArraySegment[byte]]::new($buffer)
            $resultTask = $ws.ReceiveAsync($seg, $ct)
            $resultTask.Wait()
            $res = $resultTask.Result
            $mem.Write($buffer, 0, $res.Count)
        } while (-not $res.EndOfMessage)
    } catch {}
    return [System.Text.Encoding]::UTF8.GetString($mem.ToArray()) | ConvertFrom-Json
}

function Send-Json($payload) {
    $json = $payload | ConvertTo-Json -Depth 20 -Compress
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($json)
    $seg = [System.ArraySegment[byte]]::new($bytes)
    $ws.SendAsync($seg, [System.Net.WebSockets.WebSocketMessageType]::Text, $true, $ct).Wait()
}

# ---------- read Hello (op 0) ----------
$hello = Receive-Json
$challenge = $null
$salt = $null
$rpcVersion = 1
if ($hello.d.authentication) {
    $challenge = $hello.d.authentication.challenge
    $salt = $hello.d.authentication.salt
}
if ($hello.d.rpcVersion) { $rpcVersion = $hello.d.rpcVersion }

# ---------- authenticate (Identify = op 1) ----------
$secret = Get-SHA256Hex ($Password + $salt)
$authString = Get-SHA256Hex ($secret + $challenge)
$identify = @{
    op = 1
    d  = @{
        rpcVersion       = $rpcVersion
        eventSubscriptions = 0
    }
}
if ($authString) { $identify.d.authentication = $authString }
Send-Json $identify

# ---------- optional: list requests ----------
if ($ListRequests) {
    $req = @{ op = 6; d = @{ requestType = 'GetVersion'; requestId = [guid]::NewGuid().ToString() } }
    Send-Json $req
    $resp = Receive-Json
    if ($resp.d.responseData.availableRequests) {
        Write-Host "Available requests:"
        $resp.d.responseData.availableRequests | Sort-Object | ForEach-Object { Write-Host "  $_" }
    }
    exit 0
}

# ---------- send the actual request (Request = op 6) ----------
$data = $null
if ($RequestDataFile) { $data = Get-Content $RequestDataFile -Raw | ConvertFrom-Json }
if ($RequestDataJson) { $data = $RequestDataJson | ConvertFrom-Json }
$req = @{
    op = 6
    d  = @{
        requestType = $RequestType
        requestId   = [guid]::NewGuid().ToString()
    }
}
if ($data) { $req.d.requestData = $data }
Send-Json $req

# ---------- read response, skipping Identified(2)/Event(5) until Response(7) ----------
$resp = $null
for ($i = 0; $i -lt 5; $i++) {
    $resp = Receive-Json
    if ($resp -and $resp.op -eq 7) { break }
}
if ($resp -and $resp.op -eq 7) {
    $status = $resp.d.requestStatus
    Write-Host "Request: $($resp.d.requestType) -> result=$($status.result) code=$($status.code)"
    if (-not $status.result) { Write-Host "  error: $($status.comment)" -ForegroundColor Red }
    if ($resp.d.responseData) {
        $resp.d.responseData | ConvertTo-Json -Depth 15 | Write-Host
    }
} else {
    Write-Host "Timeout waiting for response" -ForegroundColor Red
}

$ws.Dispose()
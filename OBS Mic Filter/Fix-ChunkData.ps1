#Requires -Version 5.1
# Replaces the chunk_data for TDR Kotelnikov, TDR Nova, and TDR VOS SlickEQ
# in BOTH Back Office scene collection files. This is needed because OBS
# sometimes overwrites chunk_data with default plugin values when it loads
# a scene collection whose VST plugin is not in OBS's plugin cache. After
# running this, restart OBS.
$ErrorActionPreference = 'Stop'
$scenesDir = Join-Path $env:APPDATA 'obs-studio\basic\scenes'

function Get-JsonProperty {
    # Strict-mode-safe property reader: returns $null instead of throwing
    # when the property does not exist on the object.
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

## The correct chunk_data values (matches Apply-Mic-Filter.ps1)
$correct = @{
    'TDR Kotelnikov' = @{
        chunk_hash = 'a35263ec901fa565f86c53ad32bbeb16'
        chunk_data = 'VkMyIXYEAAA8P3htbCB2ZXJzaW9uPSIxLjAiIGVuY29kaW5nPSJVVEYtOCI/PiA8VERSS290ZWxuaWtvdiB0aHJlc2hvbGRQYXJhbT0iLTI4LjAiIHBlYWtDcmVzdFBhcmFtPSIzLjAiIHNvZnRLbmVlUGFyYW09IjEuMCIgcmF0aW9QYXJhbT0iMy4wIiBhdHRhY2tQYXJhbT0iMS4wIiByZWxlYXNlUGVha1BhcmFtPSI4MCIgcmVsZWFzZVJNU1BhcmFtPSIxODAiIG1ha2VVcFBhcmFtPSI3LjAiIGRyeU1peFBhcmFtPSJvZmYiIGRyeVdldFBhcmFtPSIwLjAiIGRyeU1peE1vZGVQYXJhbT0iRHJ5IE1peCIgb3V0R2FpblBhcmFtPSIwLjAiIGtleUhQRnJlcXVlbmN5UGFyYW09IjgwIiBrZXlIUFNsb3BlUGFyYW09IjNkQi9vY3QiIGtleVN0ZXJlb0RpZmZQYXJhbT0iODAiIGRlbHRhUGFyYW09Ik9mZiIgYnlwYXNzUGFyYW09Ik9mZiIgcXVhbGl0eVBhcmFtPSJQcmVjaXNlIiBtb2RlUGFyYW09IlN0ZXJlbyIgZ3JEaXNwU2NhbGVQYXJhbT0iMCIgZ3JEaXNwTW9kZVBhcmFtPSJHYWluIFJlZHVjdGlvbiI+PGxvZ2ljYWwgdGhyZXNob2xkUGFyYW09Ii0yOC4wIiBwZWFrQ3Jlc3RQYXJhbT0iMy4wIiBzb2Z0S25lZVBhcmFtPSIxLjAiIHJhdGlvUGFyYW09IjMuMCIgYXR0YWNrUGFyYW09IjEuMCIgcmVsZWFzZVBlYWtQYXJhbT0iODAuMCIgcmVsZWFzZVJNU1BhcmFtPSIxODAuMCIgbWFrZVVwUGFyYW09IjcuMCIgZHJ5TWl4UGFyYW09Ii02MC4wIiBkcnlXZXRQYXJhbT0iMC4wIiBkcnlNaXhNb2RlUGFyYW09IjAuMCIgb3V0R2FpblBhcmFtPSIwLjAiIGtleUhQRnJlcXVlbmN5UGFyYW09IjgwLjAiIGtleUhQU2xvcGVQYXJhbT0iMS4wIiBrZXlTdGVyZW9EaWZmUGFyYW09IjgwLjAiIGRlbHRhUGFyYW09IjAuMCIgYnlwYXNzUGFyYW09IjAuMCIgcXVhbGl0eVBhcmFtPSIxLjAiIG1vZGVQYXJhbT0iMS4wIiBnckRpc3BTY2FsZVBhcmFtPSIwLjAiIGdyRGlzcE1vZGVQYXJhbT0iMC4wIi8+PHByZXNldHMgYWN0aXZlPSIxIj48cHJlc2V0IF9Ob189IjEiIF9OYW1lXz0iRGVmYXVsdCIvPjwvcHJlc2V0cz48QSBfQWN0aXZlXz0iMSIvPjxCIF9BY3RpdmVfPSIwIiBfTGlua2VkXz0iMSIvPjx1bmRvLz48aW5mbyB2ZXJzaW9uPSIxLjYuNyIvPjxwYXJhbSBpbnN0YW5jZT0iVERSIEtvdGVsbmlrb3YgKDEpIi8+PC9URFJLb3RlbG5pa292PgA='
    }
    'TDR Nova' = @{
        chunk_hash = 'bf6f2faff161c5aebab7c016bc86c51a'
        chunk_data = 'VkMyIWINAAA8P3htbCB2ZXJzaW9uPSIxLjAiIGVuY29kaW5nPSJVVEYtOCI/PiA8VERSTm92YSBiYW5kU2VsZWN0ZWRfMT0iT2ZmIiBiYW5kQWN0aXZlXzE9Ik9uIiBiYW5kR2Fpbl8xPSIyLjUiIGJhbmRRXzE9IjAuNTAiIGJhbmRGcmVxXzE9IjEyMCIgYmFuZFR5cGVfMT0iSGlnaCBTIiBiYW5kRHluQWN0aXZlXzE9Ik9uIiBiYW5kRHluVGhyZXNob2xkXzE9IjAuMCIgYmFuZER5blJhdGlvXzE9IjIuMCIgYmFuZER5blNwbGl0XzE9Ik9uIiBiYW5kRHluQXR0YWNrXzE9IjIwIiBiYW5kRHluUmVsZWFzZV8xPSIyMDAiIGJhbmRTZWxlY3RlZF8yPSJPZmYiIGJhbmRBY3RpdmVfMj0iT24iIGJhbmRHYWluXzI9Ii0xLjAiIGJhbmRRXzI9IjEuMDAiIGJhbmRGcmVxXzI9IjE4MCIgYmFuZFR5cGVfMj0iQmVsbCIgYmFuZER5bkFjdGl2ZV8yPSJPbiIgYmFuZER5blRocmVzaG9sZF8yPSIwLjAiIGJhbmREeW5SYXRpb18yPSIyLjAiIGJhbmREeW5TcGxpdF8yPSJPbiIgYmFuZER5bkF0dGFja18yPSIxMCIgYmFuZER5blJlbGVhc2VfMj0iMTgwIiBiYW5kU2VsZWN0ZWRfMz0iT2ZmIiBiYW5kQWN0aXZlXzM9Ik9uIiBiYW5kR2Fpbl8zPSIxLjAiIGJhbmRRXzM9IjEuMDAiIGJhbmRGcmVxXzM9IjMwMDAiIGJhbmRUeXBlXzM9IkJlbGwiIGJhbmREeW5BY3RpdmVfMz0iT24iIGJhbmREeW5UaHJlc2hvbGRfMz0iLTMwLjAiIGJhbmREeW5SYXRpb18zPSIyLjAiIGJhbmREeW5TcGxpdF8zPSJPbiIgYmFuZER5bkF0dGFja18zPSIxMCIgYmFuZER5blJlbGVhc2VfMz0iMTAwIiBiYW5kU2VsZWN0ZWRfND0iT2ZmIiBiYW5kQWN0aXZlXzQ9Ik9uIiBiYW5kR2Fpbl80PSItMi4wIiBiYW5kUV80PSIxLjYwIiBiYW5kRnJlcV80PSI4MDAwIiBiYW5kVHlwZV80PSJIaWdoIFMiIGJhbmREeW5BY3RpdmVfND0iT24iIGJhbmREeW5UaHJlc2hvbGRfND0iLTMzLjAiIGJhbmREeW5SYXRpb180PSIzLjAiIGJhbmREeW5TcGxpdF80PSJPbiIgYmFuZER5bkF0dGFja180PSIxLjAiIGJhbmREeW5SZWxlYXNlXzQ9IjUwIiBocFNlbGVjdGVkX21hc3Rlcj0iT2ZmIiBocEFjdGl2ZV9tYXN0ZXI9Ik9uIiBocEZyZXFfbWFzdGVyPSI2MCIgaHBUeXBlX21hc3Rlcj0iMjRkQi9vY3QiIGxwU2VsZWN0ZWRfbWFzdGVyPSJPZmYiIGxwQWN0aXZlX21hc3Rlcj0iT24iIGxwRnJlcV9tYXN0ZXI9IjMwMDAwIiBscFR5cGVfbWFzdGVyPSIyNGRCL29jdCIgYmFuZEdhaW5fd2lkZT0iMC4wIiBiYW5kRHluQWN0aXZlX3dpZGU9Ik9uIiBiYW5kRHluVGhyZXNob2xkX3dpZGU9IjAuMCIgYmFuZER5blJhdGlvX3dpZGU9IjEuNSIgYmFuZER5bkF0dGFja193aWRlPSI4LjAiIGJhbmREeW5SZWxlYXNlX3dpZGU9IjIwMCIgYnlwYXNzX21hc3Rlcj0iT2ZmIiBkZWx0YV9tYXN0ZXI9Ik9mZiIgZHJ5TWl4X21hc3Rlcj0iMTAwLjAiIGdhaW5fbWFzdGVyPSI1LjAiIGVxQXV0b0dhaW5QYXJhbT0iT24iIHF1YWxpdHlQYXJhbT0iUHJlY2lzZS0iIGNoYW5uZWxzUGFyYW09IlN0ZXJlbyIgYW5hbHl6ZXJNb2RlUGFyYW09IkFuYWx5emVyOiBPdXQiIGRpc3BsYXlFcVJhbmdlUGFyYW09Ii0vKyAxMiBkQiIgZGlzcGxheUZGVFJhbmdlUGFyYW09IjQ4IGRCIiBzaWRlY2hhaW5Nb2RlUGFyYW09IkludCBTQyIgYW5hbHl6ZXJTcGVlZFBhcmFtPSJOb3JtYWwiIHNvbG89Ik9mZiI+PGxvZ2ljYWwgYmFuZFNlbGVjdGVkXzE9IjAuMCIgYmFuZEFjdGl2ZV8xPSIxLjAiIGJhbmRHYWluXzE9IjIuNSIgYmFuZFFfMT0iMC41IiBiYW5kRnJlcV8xPSIxMjAuMCIgYmFuZFR5cGVfMT0iMi4wIiBiYW5kRHluQWN0aXZlXzE9IjEuMCIgYmFuZER5blRocmVzaG9sZF8xPSIwLjAiIGJhbmREeW5SYXRpb18xPSIyLjAiIGJhbmREeW5TcGxpdF8xPSIxLjAiIGJhbmREeW5BdHRhY2tfMT0iMjAuMCIgYmFuZER5blJlbGVhc2VfMT0iMjAwLjAiIGJhbmRTZWxlY3RlZF8yPSIwLjAiIGJhbmRBY3RpdmVfMj0iMS4wIiBiYW5kR2Fpbl8yPSItMS4wIiBiYW5kUV8yPSIxLjAiIGJhbmRGcmVxXzI9IjE4MC4wIiBiYW5kVHlwZV8yPSIxLjAiIGJhbmREeW5BY3RpdmVfMj0iMS4wIiBiYW5kRHluVGhyZXNob2xkXzI9IjAuMCIgYmFuZER5blJhdGlvXzI9IjIuMCIgYmFuZER5blNwbGl0XzI9IjEuMCIgYmFuZER5bkF0dGFja18yPSIxMC4wIiBiYW5kRHluUmVsZWFzZV8yPSIxODAuMCIgYmFuZFNlbGVjdGVkXzM9IjAuMCIgYmFuZEFjdGl2ZV8zPSIxLjAiIGJhbmRHYWluXzM9IjEuMCIgYmFuZFFfMz0iMS4wIiBiYW5kRnJlcV8zPSIzMDAwLjAiIGJhbmRUeXBlXzM9IjEuMCIgYmFuZER5bkFjdGl2ZV8zPSIxLjAiIGJhbmREeW5UaHJlc2hvbGRfMz0iLTMwLjAiIGJhbmREeW5SYXRpb18zPSIyLjAiIGJhbmREeW5TcGxpdF8zPSIxLjAiIGJhbmREeW5BdHRhY2tfMz0iMTAuMCIgYmFuZER5blJlbGVhc2VfMz0iMTAwLjAiIGJhbmRTZWxlY3RlZF80PSIwLjAiIGJhbmRBY3RpdmVfND0iMS4wIiBiYW5kR2Fpbl80PSItMi4wIiBiYW5kUV80PSIxLjYiIGJhbmRGcmVxXzQ9IjgwMDAuMCIgYmFuZFR5cGVfND0iMi4wIiBiYW5kRHluQWN0aXZlXzQ9IjEuMCIgYmFuZER5blRocmVzaG9sZF80PSItMzMuMCIgYmFuZER5blJhdGlvXzQ9IjMuMCIgYmFuZER5blNwbGl0XzQ9IjEuMCIgYmFuZER5bkF0dGFja180PSIxLjAiIGJhbmREeW5SZWxlYXNlXzQ9IjUwLjAiIGhwU2VsZWN0ZWRfbWFzdGVyPSIwLjAiIGhwQWN0aXZlX21hc3Rlcj0iMS4wIiBocEZyZXFfbWFzdGVyPSI2MC4wIiBocFR5cGVfbWFzdGVyPSIyLjAiIGxwU2VsZWN0ZWRfbWFzdGVyPSIwLjAiIGxwQWN0aXZlX21hc3Rlcj0iMS4wIiBscEZyZXFfbWFzdGVyPSIzMDAwMC4wIiBscFR5cGVfbWFzdGVyPSIyLjAiIGJhbmRHYWluX3dpZGU9IjAuMCIgYmFuZER5bkFjdGl2ZV93aWRlPSIxLjAiIGJhbmREeW5UaHJlc2hvbGRfd2lkZT0iMC4wIiBiYW5kRHluUmF0aW9fd2lkZT0iMS41IiBiYW5kRHluQXR0YWNrX3dpZGU9IjguMCIgYmFuZER5blJlbGVhc2Vfd2lkZT0iMjAwLjAiIGJ5cGFzc19tYXN0ZXI9IjAuMCIgZGVsdGFfbWFzdGVyPSIwLjAiIGRyeU1peF9tYXN0ZXI9IjEwMC4wIiBnYWluX21hc3Rlcj0iNS4wIiBlcUF1dG9HYWluUGFyYW09IjEuMCIgcXVhbGl0eVBhcmFtPSIyLjAiIGNoYW5uZWxzUGFyYW09IjEuMCIgYW5hbHl6ZXJNb2RlUGFyYW09IjEuMCIgZGlzcGxheUVxUmFuZ2VQYXJhbT0iMC4wIiBkaXNwbGF5RkZUUmFuZ2VQYXJhbT0iMC4wIiBzaWRlY2hhaW5Nb2RlUGFyYW09IjAuMCIgYW5hbHl6ZXJTcGVlZFBhcmFtPSIxLjAiIHNvbG89IjAuMCIvPjxwcmVzZXRzIGFjdGl2ZT0iMSI+PHByZXNldCBfTm9fPSIxIiBfTmFtZV89IkRlZmF1bHQiLz48L3ByZXNldHM+PEEgX0FjdGl2ZV89IjEiLz48QiBfQWN0aXZlXz0iMCIgX0xpbmtlZF89IjEiLz48dW5kby8+PGluZm8gdmVyc2lvbj0iMi4yLjIiLz48cGFyYW0gaW5zdGFuY2U9IlREUiBOb3ZhICgxKSIvPjwvVERSTm92YT4A'
    }
    'TDR VOS SlickEQ' = @{
        chunk_hash = '056439c79f87b5cfc0c3bb18e0f1b07f'
        chunk_data = 'VkMyIa0EAAA8P3htbCB2ZXJzaW9uPSIxLjAiIGVuY29kaW5nPSJVVEYtOCI/PiA8VERSVk9TU2xpY2tFUSBsb3dCYW5kR2FpblBhcmFtPSIyLjUiIGxvd0JhbmRGcmVxUGFyYW09IjkwIiBsb3dCYW5kU2hhcGVQYXJhbT0iU2hlbGYiIG1pZEJhbmRHYWluUGFyYW09IjAuMCIgbWlkQmFuZEZyZXFQYXJhbT0iMTAwMCIgaGlnaEJhbmRHYWluUGFyYW09IjMuMCIgaGlnaEJhbmRGcmVxUGFyYW09Ijk1MDAiIGhpZ2hCYW5kU2hhcGVQYXJhbT0iU2hlbGYiIGVxTW9kZWxQYXJhbT0iR2VybWFuIiBlcVNhdFBhcmFtPSJPbiIgaHBGcmVxUGFyYW09IjMwIiBvdXRTYXRNb2RlbFBhcmFtPSJEZWVwIiBvdXRTYXREcml2ZVBhcmFtPSIyLjAiIG91dEdhaW5QYXJhbT0iMC4wIiBieXBhc3NQYXJhbT0iT2ZmIiBtb2RlUGFyYW09IlN0ZXJlbyIgbG93QmFuZEJ5cGFzc1BhcmFtPSJPZmYiIG1pZEJhbmRCeXBhc3NQYXJhbT0iT2ZmIiBoaWdoQmFuZEJ5cGFzc1BhcmFtPSJPZmYiIGF1dG9HYWluUGFyYW09Ik9uIiBxdWFsaXR5UGFyYW09IkZ1bGwiPjxsb2dpY2FsIGxvd0JhbmRHYWluUGFyYW09IjIuNSIgbG93QmFuZEZyZXFQYXJhbT0iOTAuMCIgbG93QmFuZFNoYXBlUGFyYW09IjAuMCIgbWlkQmFuZEdhaW5QYXJhbT0iMC4wIiBtaWRCYW5kRnJlcVBhcmFtPSIxMDAwLjAiIGhpZ2hCYW5kR2FpblBhcmFtPSIzLjAiIGhpZ2hCYW5kRnJlcVBhcmFtPSI5NTAwLjAiIGhpZ2hCYW5kU2hhcGVQYXJhbT0iMC4wIiBlcU1vZGVsUGFyYW09IjIuMCIgZXFTYXRQYXJhbT0iMS4wIiBocEZyZXFQYXJhbT0iMzAuMCIgb3V0U2F0TW9kZWxQYXJhbT0iMy4wIiBvdXRTYXREcml2ZVBhcmFtPSIyLjAiIG91dEdhaW5QYXJhbT0iMC4wIiBieXBhc3NQYXJhbT0iMC4wIiBtb2RlUGFyYW09IjEuMCIgbG93QmFuZEJ5cGFzc1BhcmFtPSIwLjAiIG1pZEJhbmRCeXBhc3NQYXJhbT0iMC4wIiBoaWdoQmFuZEJ5cGFzc1BhcmFtPSIwLjAiIGF1dG9HYWluUGFyYW09IjEuMCIgcXVhbGl0eVBhcmFtPSIwLjAiLz48cHJlc2V0cyBhY3RpdmU9IjciPjxwcmVzZXQgX05vXz0iNyIgX05hbWVfPSJNYXN0ZXJpbmcgMSIvPjwvcHJlc2V0cz48QSBfQWN0aXZlXz0iMSIvPjxCIF9BY3RpdmVfPSIwIiBfTGlua2VkXz0iMSIvPjx1bmRvLz48aW5mbyB2ZXJzaW9uPSIxLjMuOSIvPjxwYXJhbSBpbnN0YW5jZT0iVEVSIFZPUyBTbGlja0VRICgxKSIvPjwvVERSVk9TU2xpY2tFUT4A'
    }
}

# SlickEQ state of the rollback collection "Back Office (Old)"
$legacySlickEq = 'VkMyIa8EAAA8P3htbCB2ZXJzaW9uPSIxLjAiIGVuY29kaW5nPSJVVEYtOCI/PiA8VERSVk9TU2xpY2tFUSBsb3dCYW5kR2FpblBhcmFtPSIyLjAiIGxvd0JhbmRGcmVxUGFyYW09IjkwIiBsb3dCYW5kU2hhcGVQYXJhbT0iU2hlbGYiIG1pZEJhbmRHYWluUGFyYW09IjEuNiIgbWlkQmFuZEZyZXFQYXJhbT0iMTAwMCIgaGlnaEJhbmRHYWluUGFyYW09IjIuMCIgaGlnaEJhbmRGcmVxUGFyYW09Ijk1MDAiIGhpZ2hCYW5kU2hhcGVQYXJhbT0iU2hlbGYiIGVxTW9kZWxQYXJhbT0iR2VybWFuIiBlcVNhdFBhcmFtPSJPbiIgaHBGcmVxUGFyYW09IjMwIiBvdXRTYXRNb2RlbFBhcmFtPSJEZWVwIiBvdXRTYXREcml2ZVBhcmFtPSIxMi4wIiBvdXRHYWluUGFyYW09IjAuMCIgYnlwYXNzUGFyYW09Ik9mZiIgbW9kZVBhcmFtPSJTdGVyZW8iIGxvd0JhbmRCeXBhc3NQYXJhbT0iT2ZmIiBtaWRCYW5kQnlwYXNzUGFyYW09Ik9mZiIgaGlnaEJhbmRCeXBhc3NQYXJhbT0iT2ZmIiBhdXRvR2FpblBhcmFtPSJPbiIgcXVhbGl0eVBhcmFtPSJGdWxsIj48bG9naWNhbCBsb3dCYW5kR2FpblBhcmFtPSIyLjAiIGxvd0JhbmRGcmVxUGFyYW09IjkwLjAiIGxvd0JhbmRTaGFwZVBhcmFtPSIwLjAiIG1pZEJhbmRHYWluUGFyYW09IjEuNiIgbWlkQmFuZEZyZXFQYXJhbT0iMTAwMC4wIiBoaWdoQmFuZEdhaW5QYXJhbT0iMi4wIiBoaWdoQmFuZEZyZXFQYXJhbT0iOTUwMC4wIiBoaWdoQmFuZFNoYXBlUGFyYW09IjAuMCIgZXFNb2RlbFBhcmFtPSIyLjAiIGVxU2F0UGFyYW09IjEuMCIgaHBGcmVxUGFyYW09IjMwLjAiIG91dFNhdE1vZGVsUGFyYW09IjMuMCIgb3V0U2F0RHJpdmVQYXJhbT0iMTIuMCIgb3V0R2FpblBhcmFtPSIwLjAiIGJ5cGFzc1BhcmFtPSIwLjAiIG1vZGVQYXJhbT0iMS4wIiBsb3dCYW5kQnlwYXNzUGFyYW09IjAuMCIgbWlkQmFuZEJ5cGFzc1BhcmFtPSIwLjAiIGhpZ2hCYW5kQnlwYXNzUGFyYW09IjAuMCIgYXV0b0dhaW5QYXJhbT0iMS4wIiBxdWFsaXR5UGFyYW09IjAuMCIvPjxwcmVzZXRzIGFjdGl2ZT0iNyI+PHByZXNldCBfTm9fPSI3IiBfTmFtZV89Ik1hc3RlcmluZyAxIi8+PC9wcmVzZXRzPjxBIF9BY3RpdmVfPSIxIi8+PEIgX0FjdGl2ZV89IjAiIF9MaW5rZWRfPSIxIi8+PHVuZG8vPjxpbmZvIHZlcnNpb249IjEuMy45Ii8+PHBhcmFtIGluc3RhbmNlPSJURVIgVk9TIFNsaWNrRVEgKDEpIi8+PC9URFJWT1NTbGlja0VRPgA='

# Process both scene collection files
$sceneFiles = @('Back Office.json', 'Back Office (Old).json')
$anyFixed = $false
foreach ($sceneFileName in $sceneFiles) {
    $obsConfig = Join-Path $scenesDir $sceneFileName
    if (-not (Test-Path $obsConfig)) {
        Write-Warn "Skipping $sceneFileName (not found)"
        continue
    }

    # Clear read-only if set
    $item = Get-Item -LiteralPath $obsConfig
    if ($item.IsReadOnly) { $item.IsReadOnly = $false }

    Write-Host ""
    Write-Host "=== $sceneFileName ===" -ForegroundColor Cyan
    $json = Get-Content -LiteralPath $obsConfig -Raw | ConvertFrom-Json

    # Back up first
    $backup = "$obsConfig.fix-backup-$(Get-Random)"
    Copy-Item -LiteralPath $obsConfig -Destination $backup
    Write-Host "  Backup: $backup" -ForegroundColor DarkGray

    # Update the JSON
    $fixed = 0
    foreach ($f in @(Get-MicFilters $json)) {
        if ($correct.ContainsKey($f.name)) {
            $current = $f.settings.chunk_data
            $expected = $correct[$f.name].chunk_data
            if ($sceneFileName -eq 'Back Office (Old).json' -and $f.name -eq 'TDR VOS SlickEQ') { $expected = $legacySlickEq }
            if ($current -ne $expected) {
                $f.settings.chunk_hash = $correct[$f.name].chunk_hash
                $f.settings.chunk_data = $expected
                $fixed++
                Write-Host "  [FIXED] $($f.name) - chunk_data was wrong, restored" -ForegroundColor Green
            } else {
                Write-Host "  [OK]    $($f.name) - chunk_data already correct" -ForegroundColor DarkGray
            }
        }
    }

    if ($fixed -gt 0) {
        $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
        [System.IO.File]::WriteAllText($obsConfig, ($json | ConvertTo-Json -Depth 30), $utf8NoBom)
        Write-Host "  $fixed plugin(s) fixed in $obsConfig" -ForegroundColor Green
        $anyFixed = $true
    } else {
        Write-Host "  All TDR plugin chunk_data values were already correct." -ForegroundColor Green
    }
}

Write-Host ""
if ($anyFixed) {
    Write-Host "One or more scene collections were fixed. Restart OBS to apply." -ForegroundColor Yellow
} else {
    Write-Host "All scene collections are correct. No changes needed." -ForegroundColor Green
}

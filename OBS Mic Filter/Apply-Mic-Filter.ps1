#Requires -Version 5.1
<#
  Back Office Mic Filter - OBS Setup Tool
  One-click installer that applies an exact OBS Studio microphone filter chain
  to a fresh OBS install, including:
    - downloading and installing OBS Studio if it is missing,
    - copying the portable TDR Nova, TDR Kotelnikov, and TDR VOS SlickEQ VST2 .dll files
      (bundled in ..\VST-Plugins\TDR) into the Windows VST folder
      (auto-detected for Windows 10 / 11),
    - installing the VB-Audio Virtual Cable (VB-CABLE) driver,
    - setting VB-CABLE "CABLE Input" as the OBS Monitoring Device
      (Settings > Audio > Advanced > Monitoring Device),
    - turning off Windows audio enhancements (Voice Clarity) for the
      default microphone, so noise is not removed twice.

  Final mic filter chain (Back Office scene collection, AuxAudioDevice1):
    1. Noise Suppression      (RNNoise)               ENABLED
    2. Noise Gate             (Bangla-tuned)          disabled (kept as a one-click toggle)
    3. TDR Nova               (dynamic EQ)            ENABLED
    4. TDR Kotelnikov         (transparent compressor) ENABLED
    5. TDR VOS SlickEQ        (final tone / warmth)   ENABLED
    6. Gain                   (+10 dB)                ENABLED
    7. Limiter                (built-in, -1 dB)       ENABLED

  Fully automatic: detects what is already installed and only does what is
  needed. Run with -DryRun to preview without changing anything.
#>

param(
    [switch]$DryRun,
    [switch]$Uninstall
)
Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
$ScriptDir            = Split-Path -Parent $MyInvocation.MyCommand.Path
# Portable TDR plugin bundle lives inside the tool folder so the tool is
# fully self-contained. Expects the structure:
#   OBS_Mic_Filter_Tool\VST-Plugins\All TDR x64 Plugins\*.dll
$PortableVstDir       = Join-Path $ScriptDir 'VST-Plugins\All TDR x64 Plugins'
$VbCableDir           = Join-Path $ScriptDir 'VBCABLE_Driver_Pack45'
$VbCableSetup64       = Join-Path $VbCableDir 'VBCABLE_Setup_x64.exe'
$VbCableSetup32       = Join-Path $VbCableDir 'VBCABLE_Setup.exe'
$SceneCollectionName  = 'Back Office'
$SceneCollectionFile  = "$SceneCollectionName.json"
# Legacy scene collection (the original 5-filter chain - for easy rollback).
$LegacySceneCollectionName = 'Back Office (Old)'
$LegacySceneCollectionFile = 'Back Office (Old).json'
# Profile display name (with space) and on-disk folder name (underscore -
# matches OBS's own behaviour: profile names are normalised to filesystem-safe
# form when the folder is created).
$ProfileName          = 'Back Office'
$ProfileDirName       = 'Back_Office'

# --- VST chunk data (exact binary VST2 chunks with OBS VC2! header + 4-byte length prefix) ---
# The ChunkHash values are the MD5 of each plugin .dll (that is what OBS checks),
# so they only change when a .dll is replaced, not when a setting changes.
# Kotelnikov: thresh=-28, ratio=3.0, attack=1.0, rel_peak=80, rel_rms=180,
#             makeup=+7.0, out_gain=0, sc_hp=80Hz, quality=Precise, mode=Stereo
$KotelnikovChunkData = 'VkMyIXYEAAA8P3htbCB2ZXJzaW9uPSIxLjAiIGVuY29kaW5nPSJVVEYtOCI/PiA8VERSS290ZWxuaWtvdiB0aHJlc2hvbGRQYXJhbT0iLTI4LjAiIHBlYWtDcmVzdFBhcmFtPSIzLjAiIHNvZnRLbmVlUGFyYW09IjEuMCIgcmF0aW9QYXJhbT0iMy4wIiBhdHRhY2tQYXJhbT0iMS4wIiByZWxlYXNlUGVha1BhcmFtPSI4MCIgcmVsZWFzZVJNU1BhcmFtPSIxODAiIG1ha2VVcFBhcmFtPSI3LjAiIGRyeU1peFBhcmFtPSJvZmYiIGRyeVdldFBhcmFtPSIwLjAiIGRyeU1peE1vZGVQYXJhbT0iRHJ5IE1peCIgb3V0R2FpblBhcmFtPSIwLjAiIGtleUhQRnJlcXVlbmN5UGFyYW09IjgwIiBrZXlIUFNsb3BlUGFyYW09IjNkQi9vY3QiIGtleVN0ZXJlb0RpZmZQYXJhbT0iODAiIGRlbHRhUGFyYW09Ik9mZiIgYnlwYXNzUGFyYW09Ik9mZiIgcXVhbGl0eVBhcmFtPSJQcmVjaXNlIiBtb2RlUGFyYW09IlN0ZXJlbyIgZ3JEaXNwU2NhbGVQYXJhbT0iMCIgZ3JEaXNwTW9kZVBhcmFtPSJHYWluIFJlZHVjdGlvbiI+PGxvZ2ljYWwgdGhyZXNob2xkUGFyYW09Ii0yOC4wIiBwZWFrQ3Jlc3RQYXJhbT0iMy4wIiBzb2Z0S25lZVBhcmFtPSIxLjAiIHJhdGlvUGFyYW09IjMuMCIgYXR0YWNrUGFyYW09IjEuMCIgcmVsZWFzZVBlYWtQYXJhbT0iODAuMCIgcmVsZWFzZVJNU1BhcmFtPSIxODAuMCIgbWFrZVVwUGFyYW09IjcuMCIgZHJ5TWl4UGFyYW09Ii02MC4wIiBkcnlXZXRQYXJhbT0iMC4wIiBkcnlNaXhNb2RlUGFyYW09IjAuMCIgb3V0R2FpblBhcmFtPSIwLjAiIGtleUhQRnJlcXVlbmN5UGFyYW09IjgwLjAiIGtleUhQU2xvcGVQYXJhbT0iMS4wIiBrZXlTdGVyZW9EaWZmUGFyYW09IjgwLjAiIGRlbHRhUGFyYW09IjAuMCIgYnlwYXNzUGFyYW09IjAuMCIgcXVhbGl0eVBhcmFtPSIxLjAiIG1vZGVQYXJhbT0iMS4wIiBnckRpc3BTY2FsZVBhcmFtPSIwLjAiIGdyRGlzcE1vZGVQYXJhbT0iMC4wIi8+PHByZXNldHMgYWN0aXZlPSIxIj48cHJlc2V0IF9Ob189IjEiIF9OYW1lXz0iRGVmYXVsdCIvPjwvcHJlc2V0cz48QSBfQWN0aXZlXz0iMSIvPjxCIF9BY3RpdmVfPSIwIiBfTGlua2VkXz0iMSIvPjx1bmRvLz48aW5mbyB2ZXJzaW9uPSIxLjYuNyIvPjxwYXJhbSBpbnN0YW5jZT0iVERSIEtvdGVsbmlrb3YgKDEpIi8+PC9URFJLb3RlbG5pa292PgA='
$KotelnikovChunkHash = 'a35263ec901fa565f86c53ad32bbeb16'

# Nova (Free Edition): HP 60Hz 24dB, LP 30kHz 24dB,
#                      Band 1: 120Hz HighShelf +2.5dB, Band 2: 180Hz Bell -1.0dB,
#                      Band 3: 3000Hz Bell +1.0dB Dyn (thr -30, rat 2, att 10, rel 100),
#                      Band 4: 8000Hz HighShelf -2.0dB Dyn (thr -33, rat 3, att 1, rel 50),
#                      Dry 100%, Gain +5dB, EQ AutoGain On
$NovaChunkData = 'VkMyIWINAAA8P3htbCB2ZXJzaW9uPSIxLjAiIGVuY29kaW5nPSJVVEYtOCI/PiA8VERSTm92YSBiYW5kU2VsZWN0ZWRfMT0iT2ZmIiBiYW5kQWN0aXZlXzE9Ik9uIiBiYW5kR2Fpbl8xPSIyLjUiIGJhbmRRXzE9IjAuNTAiIGJhbmRGcmVxXzE9IjEyMCIgYmFuZFR5cGVfMT0iSGlnaCBTIiBiYW5kRHluQWN0aXZlXzE9Ik9uIiBiYW5kRHluVGhyZXNob2xkXzE9IjAuMCIgYmFuZER5blJhdGlvXzE9IjIuMCIgYmFuZER5blNwbGl0XzE9Ik9uIiBiYW5kRHluQXR0YWNrXzE9IjIwIiBiYW5kRHluUmVsZWFzZV8xPSIyMDAiIGJhbmRTZWxlY3RlZF8yPSJPZmYiIGJhbmRBY3RpdmVfMj0iT24iIGJhbmRHYWluXzI9Ii0xLjAiIGJhbmRRXzI9IjEuMDAiIGJhbmRGcmVxXzI9IjE4MCIgYmFuZFR5cGVfMj0iQmVsbCIgYmFuZER5bkFjdGl2ZV8yPSJPbiIgYmFuZER5blRocmVzaG9sZF8yPSIwLjAiIGJhbmREeW5SYXRpb18yPSIyLjAiIGJhbmREeW5TcGxpdF8yPSJPbiIgYmFuZER5bkF0dGFja18yPSIxMCIgYmFuZER5blJlbGVhc2VfMj0iMTgwIiBiYW5kU2VsZWN0ZWRfMz0iT2ZmIiBiYW5kQWN0aXZlXzM9Ik9uIiBiYW5kR2Fpbl8zPSIxLjAiIGJhbmRRXzM9IjEuMDAiIGJhbmRGcmVxXzM9IjMwMDAiIGJhbmRUeXBlXzM9IkJlbGwiIGJhbmREeW5BY3RpdmVfMz0iT24iIGJhbmREeW5UaHJlc2hvbGRfMz0iLTMwLjAiIGJhbmREeW5SYXRpb18zPSIyLjAiIGJhbmREeW5TcGxpdF8zPSJPbiIgYmFuZER5bkF0dGFja18zPSIxMCIgYmFuZER5blJlbGVhc2VfMz0iMTAwIiBiYW5kU2VsZWN0ZWRfND0iT2ZmIiBiYW5kQWN0aXZlXzQ9Ik9uIiBiYW5kR2Fpbl80PSItMi4wIiBiYW5kUV80PSIxLjYwIiBiYW5kRnJlcV80PSI4MDAwIiBiYW5kVHlwZV80PSJIaWdoIFMiIGJhbmREeW5BY3RpdmVfND0iT24iIGJhbmREeW5UaHJlc2hvbGRfND0iLTMzLjAiIGJhbmREeW5SYXRpb180PSIzLjAiIGJhbmREeW5TcGxpdF80PSJPbiIgYmFuZER5bkF0dGFja180PSIxLjAiIGJhbmREeW5SZWxlYXNlXzQ9IjUwIiBocFNlbGVjdGVkX21hc3Rlcj0iT2ZmIiBocEFjdGl2ZV9tYXN0ZXI9Ik9uIiBocEZyZXFfbWFzdGVyPSI2MCIgaHBUeXBlX21hc3Rlcj0iMjRkQi9vY3QiIGxwU2VsZWN0ZWRfbWFzdGVyPSJPZmYiIGxwQWN0aXZlX21hc3Rlcj0iT24iIGxwRnJlcV9tYXN0ZXI9IjMwMDAwIiBscFR5cGVfbWFzdGVyPSIyNGRCL29jdCIgYmFuZEdhaW5fd2lkZT0iMC4wIiBiYW5kRHluQWN0aXZlX3dpZGU9Ik9uIiBiYW5kRHluVGhyZXNob2xkX3dpZGU9IjAuMCIgYmFuZER5blJhdGlvX3dpZGU9IjEuNSIgYmFuZER5bkF0dGFja193aWRlPSI4LjAiIGJhbmREeW5SZWxlYXNlX3dpZGU9IjIwMCIgYnlwYXNzX21hc3Rlcj0iT2ZmIiBkZWx0YV9tYXN0ZXI9Ik9mZiIgZHJ5TWl4X21hc3Rlcj0iMTAwLjAiIGdhaW5fbWFzdGVyPSI1LjAiIGVxQXV0b0dhaW5QYXJhbT0iT24iIHF1YWxpdHlQYXJhbT0iUHJlY2lzZS0iIGNoYW5uZWxzUGFyYW09IlN0ZXJlbyIgYW5hbHl6ZXJNb2RlUGFyYW09IkFuYWx5emVyOiBPdXQiIGRpc3BsYXlFcVJhbmdlUGFyYW09Ii0vKyAxMiBkQiIgZGlzcGxheUZGVFJhbmdlUGFyYW09IjQ4IGRCIiBzaWRlY2hhaW5Nb2RlUGFyYW09IkludCBTQyIgYW5hbHl6ZXJTcGVlZFBhcmFtPSJOb3JtYWwiIHNvbG89Ik9mZiI+PGxvZ2ljYWwgYmFuZFNlbGVjdGVkXzE9IjAuMCIgYmFuZEFjdGl2ZV8xPSIxLjAiIGJhbmRHYWluXzE9IjIuNSIgYmFuZFFfMT0iMC41IiBiYW5kRnJlcV8xPSIxMjAuMCIgYmFuZFR5cGVfMT0iMi4wIiBiYW5kRHluQWN0aXZlXzE9IjEuMCIgYmFuZER5blRocmVzaG9sZF8xPSIwLjAiIGJhbmREeW5SYXRpb18xPSIyLjAiIGJhbmREeW5TcGxpdF8xPSIxLjAiIGJhbmREeW5BdHRhY2tfMT0iMjAuMCIgYmFuZER5blJlbGVhc2VfMT0iMjAwLjAiIGJhbmRTZWxlY3RlZF8yPSIwLjAiIGJhbmRBY3RpdmVfMj0iMS4wIiBiYW5kR2Fpbl8yPSItMS4wIiBiYW5kUV8yPSIxLjAiIGJhbmRGcmVxXzI9IjE4MC4wIiBiYW5kVHlwZV8yPSIxLjAiIGJhbmREeW5BY3RpdmVfMj0iMS4wIiBiYW5kRHluVGhyZXNob2xkXzI9IjAuMCIgYmFuZER5blJhdGlvXzI9IjIuMCIgYmFuZER5blNwbGl0XzI9IjEuMCIgYmFuZER5bkF0dGFja18yPSIxMC4wIiBiYW5kRHluUmVsZWFzZV8yPSIxODAuMCIgYmFuZFNlbGVjdGVkXzM9IjAuMCIgYmFuZEFjdGl2ZV8zPSIxLjAiIGJhbmRHYWluXzM9IjEuMCIgYmFuZFFfMz0iMS4wIiBiYW5kRnJlcV8zPSIzMDAwLjAiIGJhbmRUeXBlXzM9IjEuMCIgYmFuZER5bkFjdGl2ZV8zPSIxLjAiIGJhbmREeW5UaHJlc2hvbGRfMz0iLTMwLjAiIGJhbmREeW5SYXRpb18zPSIyLjAiIGJhbmREeW5TcGxpdF8zPSIxLjAiIGJhbmREeW5BdHRhY2tfMz0iMTAuMCIgYmFuZER5blJlbGVhc2VfMz0iMTAwLjAiIGJhbmRTZWxlY3RlZF80PSIwLjAiIGJhbmRBY3RpdmVfND0iMS4wIiBiYW5kR2Fpbl80PSItMi4wIiBiYW5kUV80PSIxLjYiIGJhbmRGcmVxXzQ9IjgwMDAuMCIgYmFuZFR5cGVfND0iMi4wIiBiYW5kRHluQWN0aXZlXzQ9IjEuMCIgYmFuZER5blRocmVzaG9sZF80PSItMzMuMCIgYmFuZER5blJhdGlvXzQ9IjMuMCIgYmFuZER5blNwbGl0XzQ9IjEuMCIgYmFuZER5bkF0dGFja180PSIxLjAiIGJhbmREeW5SZWxlYXNlXzQ9IjUwLjAiIGhwU2VsZWN0ZWRfbWFzdGVyPSIwLjAiIGhwQWN0aXZlX21hc3Rlcj0iMS4wIiBocEZyZXFfbWFzdGVyPSI2MC4wIiBocFR5cGVfbWFzdGVyPSIyLjAiIGxwU2VsZWN0ZWRfbWFzdGVyPSIwLjAiIGxwQWN0aXZlX21hc3Rlcj0iMS4wIiBscEZyZXFfbWFzdGVyPSIzMDAwMC4wIiBscFR5cGVfbWFzdGVyPSIyLjAiIGJhbmRHYWluX3dpZGU9IjAuMCIgYmFuZER5bkFjdGl2ZV93aWRlPSIxLjAiIGJhbmREeW5UaHJlc2hvbGRfd2lkZT0iMC4wIiBiYW5kRHluUmF0aW9fd2lkZT0iMS41IiBiYW5kRHluQXR0YWNrX3dpZGU9IjguMCIgYmFuZER5blJlbGVhc2Vfd2lkZT0iMjAwLjAiIGJ5cGFzc19tYXN0ZXI9IjAuMCIgZGVsdGFfbWFzdGVyPSIwLjAiIGRyeU1peF9tYXN0ZXI9IjEwMC4wIiBnYWluX21hc3Rlcj0iNS4wIiBlcUF1dG9HYWluUGFyYW09IjEuMCIgcXVhbGl0eVBhcmFtPSIyLjAiIGNoYW5uZWxzUGFyYW09IjEuMCIgYW5hbHl6ZXJNb2RlUGFyYW09IjEuMCIgZGlzcGxheUVxUmFuZ2VQYXJhbT0iMC4wIiBkaXNwbGF5RkZUUmFuZ2VQYXJhbT0iMC4wIiBzaWRlY2hhaW5Nb2RlUGFyYW09IjAuMCIgYW5hbHl6ZXJTcGVlZFBhcmFtPSIxLjAiIHNvbG89IjAuMCIvPjxwcmVzZXRzIGFjdGl2ZT0iMSI+PHByZXNldCBfTm9fPSIxIiBfTmFtZV89IkRlZmF1bHQiLz48L3ByZXNldHM+PEEgX0FjdGl2ZV89IjEiLz48QiBfQWN0aXZlXz0iMCIgX0xpbmtlZF89IjEiLz48dW5kby8+PGluZm8gdmVyc2lvbj0iMi4yLjIiLz48cGFyYW0gaW5zdGFuY2U9IlREUiBOb3ZhICgxKSIvPjwvVERSTm92YT4A'
$NovaChunkHash = 'bf6f2faff161c5aebab7c016bc86c51a'

# SlickEQ: Final Tone / Warmth (German, Deep sat 2.0, low +2.5dB, mid 0dB, high +3.0dB)
$SlickEqChunkData = 'VkMyIa0EAAA8P3htbCB2ZXJzaW9uPSIxLjAiIGVuY29kaW5nPSJVVEYtOCI/PiA8VERSVk9TU2xpY2tFUSBsb3dCYW5kR2FpblBhcmFtPSIyLjUiIGxvd0JhbmRGcmVxUGFyYW09IjkwIiBsb3dCYW5kU2hhcGVQYXJhbT0iU2hlbGYiIG1pZEJhbmRHYWluUGFyYW09IjAuMCIgbWlkQmFuZEZyZXFQYXJhbT0iMTAwMCIgaGlnaEJhbmRHYWluUGFyYW09IjMuMCIgaGlnaEJhbmRGcmVxUGFyYW09Ijk1MDAiIGhpZ2hCYW5kU2hhcGVQYXJhbT0iU2hlbGYiIGVxTW9kZWxQYXJhbT0iR2VybWFuIiBlcVNhdFBhcmFtPSJPbiIgaHBGcmVxUGFyYW09IjMwIiBvdXRTYXRNb2RlbFBhcmFtPSJEZWVwIiBvdXRTYXREcml2ZVBhcmFtPSIyLjAiIG91dEdhaW5QYXJhbT0iMC4wIiBieXBhc3NQYXJhbT0iT2ZmIiBtb2RlUGFyYW09IlN0ZXJlbyIgbG93QmFuZEJ5cGFzc1BhcmFtPSJPZmYiIG1pZEJhbmRCeXBhc3NQYXJhbT0iT2ZmIiBoaWdoQmFuZEJ5cGFzc1BhcmFtPSJPZmYiIGF1dG9HYWluUGFyYW09Ik9uIiBxdWFsaXR5UGFyYW09IkZ1bGwiPjxsb2dpY2FsIGxvd0JhbmRHYWluUGFyYW09IjIuNSIgbG93QmFuZEZyZXFQYXJhbT0iOTAuMCIgbG93QmFuZFNoYXBlUGFyYW09IjAuMCIgbWlkQmFuZEdhaW5QYXJhbT0iMC4wIiBtaWRCYW5kRnJlcVBhcmFtPSIxMDAwLjAiIGhpZ2hCYW5kR2FpblBhcmFtPSIzLjAiIGhpZ2hCYW5kRnJlcVBhcmFtPSI5NTAwLjAiIGhpZ2hCYW5kU2hhcGVQYXJhbT0iMC4wIiBlcU1vZGVsUGFyYW09IjIuMCIgZXFTYXRQYXJhbT0iMS4wIiBocEZyZXFQYXJhbT0iMzAuMCIgb3V0U2F0TW9kZWxQYXJhbT0iMy4wIiBvdXRTYXREcml2ZVBhcmFtPSIyLjAiIG91dEdhaW5QYXJhbT0iMC4wIiBieXBhc3NQYXJhbT0iMC4wIiBtb2RlUGFyYW09IjEuMCIgbG93QmFuZEJ5cGFzc1BhcmFtPSIwLjAiIG1pZEJhbmRCeXBhc3NQYXJhbT0iMC4wIiBoaWdoQmFuZEJ5cGFzc1BhcmFtPSIwLjAiIGF1dG9HYWluUGFyYW09IjEuMCIgcXVhbGl0eVBhcmFtPSIwLjAiLz48cHJlc2V0cyBhY3RpdmU9IjciPjxwcmVzZXQgX05vXz0iNyIgX05hbWVfPSJNYXN0ZXJpbmcgMSIvPjwvcHJlc2V0cz48QSBfQWN0aXZlXz0iMSIvPjxCIF9BY3RpdmVfPSIwIiBfTGlua2VkXz0iMSIvPjx1bmRvLz48aW5mbyB2ZXJzaW9uPSIxLjMuOSIvPjxwYXJhbSBpbnN0YW5jZT0iVEVSIFZPUyBTbGlja0VRICgxKSIvPjwvVERSVk9TU2xpY2tFUT4A'
$SlickEqChunkHash = '056439c79f87b5cfc0c3bb18e0f1b07f'
# SlickEQ state of the rollback collection "Back Office (Old)" - do not retune.
$LegacySlickEqChunkData = 'VkMyIa8EAAA8P3htbCB2ZXJzaW9uPSIxLjAiIGVuY29kaW5nPSJVVEYtOCI/PiA8VERSVk9TU2xpY2tFUSBsb3dCYW5kR2FpblBhcmFtPSIyLjAiIGxvd0JhbmRGcmVxUGFyYW09IjkwIiBsb3dCYW5kU2hhcGVQYXJhbT0iU2hlbGYiIG1pZEJhbmRHYWluUGFyYW09IjEuNiIgbWlkQmFuZEZyZXFQYXJhbT0iMTAwMCIgaGlnaEJhbmRHYWluUGFyYW09IjIuMCIgaGlnaEJhbmRGcmVxUGFyYW09Ijk1MDAiIGhpZ2hCYW5kU2hhcGVQYXJhbT0iU2hlbGYiIGVxTW9kZWxQYXJhbT0iR2VybWFuIiBlcVNhdFBhcmFtPSJPbiIgaHBGcmVxUGFyYW09IjMwIiBvdXRTYXRNb2RlbFBhcmFtPSJEZWVwIiBvdXRTYXREcml2ZVBhcmFtPSIxMi4wIiBvdXRHYWluUGFyYW09IjAuMCIgYnlwYXNzUGFyYW09Ik9mZiIgbW9kZVBhcmFtPSJTdGVyZW8iIGxvd0JhbmRCeXBhc3NQYXJhbT0iT2ZmIiBtaWRCYW5kQnlwYXNzUGFyYW09Ik9mZiIgaGlnaEJhbmRCeXBhc3NQYXJhbT0iT2ZmIiBhdXRvR2FpblBhcmFtPSJPbiIgcXVhbGl0eVBhcmFtPSJGdWxsIj48bG9naWNhbCBsb3dCYW5kR2FpblBhcmFtPSIyLjAiIGxvd0JhbmRGcmVxUGFyYW09IjkwLjAiIGxvd0JhbmRTaGFwZVBhcmFtPSIwLjAiIG1pZEJhbmRHYWluUGFyYW09IjEuNiIgbWlkQmFuZEZyZXFQYXJhbT0iMTAwMC4wIiBoaWdoQmFuZEdhaW5QYXJhbT0iMi4wIiBoaWdoQmFuZEZyZXFQYXJhbT0iOTUwMC4wIiBoaWdoQmFuZFNoYXBlUGFyYW09IjAuMCIgZXFNb2RlbFBhcmFtPSIyLjAiIGVxU2F0UGFyYW09IjEuMCIgaHBGcmVxUGFyYW09IjMwLjAiIG91dFNhdE1vZGVsUGFyYW09IjMuMCIgb3V0U2F0RHJpdmVQYXJhbT0iMTIuMCIgb3V0R2FpblBhcmFtPSIwLjAiIGJ5cGFzc1BhcmFtPSIwLjAiIG1vZGVQYXJhbT0iMS4wIiBsb3dCYW5kQnlwYXNzUGFyYW09IjAuMCIgbWlkQmFuZEJ5cGFzc1BhcmFtPSIwLjAiIGhpZ2hCYW5kQnlwYXNzUGFyYW09IjAuMCIgYXV0b0dhaW5QYXJhbT0iMS4wIiBxdWFsaXR5UGFyYW09IjAuMCIvPjxwcmVzZXRzIGFjdGl2ZT0iNyI+PHByZXNldCBfTm9fPSI3IiBfTmFtZV89Ik1hc3RlcmluZyAxIi8+PC9wcmVzZXRzPjxBIF9BY3RpdmVfPSIxIi8+PEIgX0FjdGl2ZV89IjAiIF9MaW5rZWRfPSIxIi8+PHVuZG8vPjxpbmZvIHZlcnNpb249IjEuMy45Ii8+PHBhcmFtIGluc3RhbmNlPSJURVIgVk9TIFNsaWNrRVEgKDEpIi8+PC9URFJWT1NTbGlja0VRPgA='

# --- Output helpers ---------------------------------------------------------
function Write-Step([string]$msg) {
    Write-Host "  " -NoNewline
    Write-Host $msg -ForegroundColor Cyan
}

function Write-Ok([string]$msg) {
    Write-Host "  [OK] " -NoNewline -ForegroundColor Green
    Write-Host $msg
}

function Write-Fail([string]$msg) {
    Write-Host "  [FAIL] " -NoNewline -ForegroundColor Red
    Write-Host $msg
}

function Write-Warn([string]$msg) {
    Write-Host "  [!] " -NoNewline -ForegroundColor Yellow
    Write-Host $msg
}

function Get-FileSha256([string]$path) {
    return (Get-FileHash -Path $path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-Md5([string]$path) {
    return (Get-FileHash -Path $path -Algorithm MD5).Hash.ToLowerInvariant()
}

function Write-Utf8NoBom {
    # PS 5.1 Set-Content -Encoding UTF8 emits a BOM. OBS can choke on it,
    # so write the bytes directly with a UTF-8 encoder that omits the BOM.
    # Also, clear the read-only flag if set so we can write the file.
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Content
    )
    $dir = Split-Path -Parent $Path
    if ($dir -and -not (Test-Path $dir)) {
        New-Item -ItemType Directory -Path $dir -Force | Out-Null
    }
    # If the file exists and is read-only, clear it so we can write
    if (Test-Path -LiteralPath $Path) {
        $file = Get-Item -LiteralPath $Path -ErrorAction SilentlyContinue
        if ($file -and $file.IsReadOnly) {
            $file.IsReadOnly = $false
        }
    }
    $utf8 = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Content, $utf8)
    # IMPORTANT: Do NOT set IsReadOnly here. OBS must be able to write the scene
    # file on a clean exit in order to persist the VST state. Setting read-only
    # causes OBS to log "Could not save scene data" and the settings reset on the
    # next launch.
}

function Save-UrlWithProgress {
    # Downloads a URL to a file. Tries BITS first (fastest, resumable, full
    # bandwidth), then falls back to HttpClient streaming with a 1 MB buffer.
    param(
        [Parameter(Mandatory)][string]$Url,
        [Parameter(Mandatory)][string]$Destination
    )

    # --- Attempt 1: BITS (Background Intelligent Transfer Service) -----------
    $bits = $null
    try { $bits = Get-Command Start-BitsTransfer -ErrorAction Stop } catch {}
    if ($bits) {
        try {
            Write-Host "  Downloading via BITS (fast)..." -ForegroundColor Cyan -NoNewline
            Start-BitsTransfer -Source $Url -Destination $Destination `
                -DisplayName 'OBS Studio Installer' -ErrorAction Stop
            Write-Host " done." -ForegroundColor Green
            return
        } catch {
            Write-Host ""
            Write-Warn "BITS failed ($($_.Exception.Message)), falling back to HTTP stream..."
            Remove-Item $Destination -ErrorAction SilentlyContinue
        }
    }

    # --- Fallback: HttpClient with 1 MB buffer + progress reporting ----------
    Add-Type -AssemblyName System.Net.Http
    $client = [System.Net.Http.HttpClient]::new()
    try {
        $response = $client.GetAsync($Url, [System.Net.Http.HttpCompletionOption]::ResponseHeadersRead).Result
        if (-not $response.IsSuccessStatusCode) {
            throw "HTTP $($response.StatusCode) downloading $Url"
        }
        $total  = $response.Content.Headers.ContentLength
        $stream = $response.Content.ReadAsStreamAsync().Result
        $file   = [System.IO.File]::Create($Destination)
        try {
            $buffer    = New-Object byte[] 1048576  # 1 MB buffer
            $totalRead = 0
            $lastReport = (Get-Date).AddSeconds(-2)
            while (($read = $stream.Read($buffer, 0, $buffer.Length)) -gt 0) {
                $file.Write($buffer, 0, $read)
                $totalRead += $read
                $now = Get-Date
                if (($now - $lastReport).TotalSeconds -ge 1) {
                    if ($total) {
                        $pct = [math]::Round(($totalRead / $total) * 100, 1)
                        Write-Host ("`r  Downloading... {0}% ({1:N1} MB / {2:N1} MB)" -f $pct, ($totalRead/1MB), ($total/1MB)) -NoNewline -ForegroundColor Cyan
                    } else {
                        Write-Host ("`r  Downloaded {0:N1} MB" -f ($totalRead/1MB)) -NoNewline -ForegroundColor Cyan
                    }
                    $lastReport = $now
                }
            }
        } finally {
            $file.Close()
        }
        Write-Host ''
    } finally {
        $client.Dispose()
    }
}

function Is-Admin {
    $id = [System.Security.Principal.WindowsIdentity]::GetCurrent()
    $p  = New-Object System.Security.Principal.WindowsPrincipal($id)
    return $p.IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)
}

# --- VST path resolution ---------------------------------------------------
function Get-WindowsVersionInfo {
    # Returns friendly info used in the install log.
    $os = Get-CimInstance -ClassName Win32_OperatingSystem -ErrorAction SilentlyContinue
    if (-not $os) { return @{ Name = 'Windows (unknown)'; Arch = 'x64'; Build = '0' } }
    $name = switch -Regex ($os.Caption) {
        'Windows 11' { 'Windows 11' }
        'Windows 10' { 'Windows 10' }
        'Windows Server 2022' { 'Windows Server 2022' }
        'Windows Server 2019' { 'Windows Server 2019' }
        default { $os.Caption }
    }
    return @{
        Name  = $name
        Arch  = $os.OSArchitecture
        Build = $os.BuildNumber
    }
}

function Resolve-VstInstallPath {
    # Windows 10/11 + x64: VST2 path is C:\Program Files\Steinberg\VstPlugins
    # (the official path OBS auto-scans). Fall back to the legacy Common Files
    # VST2 location if the user has customised their system.
    $candidates = @(
        (Join-Path $env:ProgramFiles 'Steinberg\VstPlugins'),
        (Join-Path $env:ProgramFiles 'Common Files\VST2'),
        (Join-Path $env:ProgramFiles 'Common Files\VSTPlugins'),
        (Join-Path $env:ProgramFiles 'VSTPlugins')
    )
    # Prefer Steinberg (the path OBS scans by default on Win 10/11).
    foreach ($d in $candidates) {
        if (Test-Path $d) { return $d }
    }
    # If none exist, create the Steinberg one (the canonical Win 10/11 path).
    $default = Join-Path $env:ProgramFiles 'Steinberg\VstPlugins'
    New-Item -ItemType Directory -Path $default -Force | Out-Null
    return $default
}

function Install-PortableVst {
    # Copies the bundled TDR Nova, TDR Kotelnikov, and TDR VOS SlickEQ .dll
    # files (VST2 x64) into the Windows VST folder. Does not run any installer.
    # If a .dll is already at the destination, it is skipped (logged as
    # "already installed") - the .dlls are portable and overwritten copies
    # would be byte-identical, so re-copying is wasted I/O.
    param([string]$vstDir)

    $files = @(
        'TDR Nova.dll',
        'TDR Kotelnikov.dll',
        'TDR VOS SlickEQ.dll'
    )

    if (-not (Test-Path $PortableVstDir)) {
        throw "Portable VST bundle not found: $PortableVstDir`nExpected: $PortableVstDir"
    }
    foreach ($name in $files) {
        $src = Join-Path $PortableVstDir $name
        if (-not (Test-Path $src)) {
            throw "Portable VST not found: $src"
        }
    }

    if (-not (Test-Path $vstDir)) {
        New-Item -ItemType Directory -Path $vstDir -Force | Out-Null
    }

    $copied = 0
    $skipped = 0
    foreach ($name in $files) {
        $src = Join-Path $PortableVstDir $name
        $dst = Join-Path $vstDir $name
        if (Test-Path $dst) {
            Write-Ok ('Already installed: {0,-22} (at {1})' -f $name, $vstDir)
            $skipped++
        } else {
            Copy-Item -LiteralPath $src -Destination $dst -Force
            Write-Ok ('Copied {0,-22} -> {1}' -f $name, $vstDir)
            $copied++
        }
    }
    Write-Step "Portable VST summary: $copied copied, $skipped already installed."
}

function Find-VstDll {
    # Returns the full path of an installed VST2 .dll, or $null.
    param([string]$FileName)
    $dirs = @(
        (Join-Path $env:ProgramFiles 'Steinberg\VstPlugins'),
        (Join-Path $env:ProgramFiles 'VSTPlugins'),
        (Join-Path $env:ProgramFiles 'Common Files\VST2'),
        (Join-Path $env:ProgramFiles 'Common Files\VSTPlugins')
    )
    foreach ($d in $dirs) {
        $p = Join-Path $d $FileName
        if (Test-Path $p) { return $p }
    }
    return $null
}

# --- OBS config helpers -----------------------------------------------------
function Backup-ObsConfig {
    # Copies the files this script will touch into a timestamped folder so
    # the user can restore them if anything goes wrong.
    param([string]$obsDir)

    # Format: obs-config-backup 06 September 2026 at 06.58 PM
    # (Note: Windows file paths do not allow colons ':', so '.' is used for time)
    $stamp   = Get-Date -Format "dd MMMM yyyy 'at' hh.mm tt"
    $archiveDir = Join-Path $ScriptDir 'archive'
    if (-not (Test-Path $archiveDir)) { New-Item -ItemType Directory -Path $archiveDir -Force | Out-Null }
    $destDir = Join-Path $archiveDir "obs-config-backup $stamp"
    New-Item -ItemType Directory -Path $destDir -Force | Out-Null
    Write-Step "Backing up existing config to: $destDir"

    $files = @(
        (Join-Path $obsDir 'user.ini'),
        (Join-Path $obsDir 'global.ini')
    )
    $profileDir = Get-ActiveProfileDir $obsDir
    if ($profileDir) {
        $files += Join-Path $obsDir "basic\profiles\$profileDir\basic.ini"
    }
    $scenesDir = Join-Path $obsDir 'basic\scenes'
    if (Test-Path $scenesDir) {
        $files += Get-ChildItem -Path $scenesDir -Filter '*.json' -ErrorAction SilentlyContinue | Select-Object -ExpandProperty FullName
    }
    foreach ($f in $files) {
        if (Test-Path $f) {
            $rel = $f.Substring($obsDir.Length).TrimStart('\','/')
            $out = Join-Path $destDir ($rel -replace '[\\\/]', '_')
            Copy-Item -LiteralPath $f -Destination $out -Force
        }
    }
    Write-Ok "Backup complete."
    return $destDir
}

function Get-ObsConfigDir {
    # Honor a custom config location if global.ini defines one.
    $globalIni = Join-Path $env:APPDATA 'obs-studio\global.ini'
    $candidates = @()
    $candidates += Join-Path $env:APPDATA 'obs-studio'
    if (Test-Path $globalIni) {
        $configKey = 'Configuration='
        $lines = @(Get-Content $globalIni)
        for ($i = 0; $i -lt $lines.Count; $i++) {
            if ($lines[$i] -match '^\[Locations\]') {
                for ($j = $i + 1; $j -lt $lines.Count; $j++) {
                    if ($lines[$j] -match '^\[') { break }
                    if ($lines[$j].StartsWith($configKey)) {
                        $cand = $lines[$j].Substring($configKey.Length).Replace('\\\\','\\')
                        $cand = $cand -replace '\\', [System.IO.Path]::DirectorySeparatorChar
                        if ($cand -and $cand -notmatch '^\{[0-9a-fA-F-]+\}$') {
                            $candidates += $cand
                        }
                    }
                }
            }
        }
    }
    foreach ($c in $candidates) {
        if (Test-Path $c) { return $c }
    }
    return $candidates[0]
}

function Get-ActiveProfileDir([string]$obsDir) {
    $userIni = Join-Path $obsDir 'user.ini'
    if (Test-Path $userIni) {
        foreach ($line in Get-Content $userIni) {
            if ($line -match '^ProfileDir=') {
                return $line.Substring(11).Trim()
            }
        }
    }
    return $null
}

function Uninstall-ObsConfig {
    # Reverses the changes this script makes. Does NOT uninstall the apps.
    param([string]$obsDir)

    Write-Step "Removing Back Office scene collections..."
    foreach ($sceneFileName in @($SceneCollectionFile, $LegacySceneCollectionFile)) {
        $sceneFile = Join-Path $obsDir "basic\scenes\$sceneFileName"
        if (Test-Path $sceneFile) {
            Remove-Item -LiteralPath $sceneFile -Force
            Write-Ok "Removed: $sceneFile"
        } else {
            Write-Warn "Scene collection not found: $sceneFile"
        }
    }

    Write-Step "Reverting MonitoringDevice in active profile..."
    $profileDir = Get-ActiveProfileDir $obsDir
    if ($profileDir) {
        $basicIni = Join-Path $obsDir "basic\profiles\$profileDir\basic.ini"
        if (Test-Path $basicIni) {
            $lines = [System.Collections.Generic.List[string]](Get-Content $basicIni)
            for ($i = $lines.Count - 1; $i -ge 0; $i--) {
                if ($lines[$i] -match '^MonitoringDevice(Id|Name)=') {
                    $lines.RemoveAt($i)
                }
            }
            $lines | Set-Content -Path $basicIni -Encoding ASCII
            Write-Ok "Removed MonitoringDevice settings from: $basicIni"
        }
    }

    Write-Step "Reverting user.ini..."
    $userIni = Join-Path $obsDir 'user.ini'
    if (Test-Path $userIni) {
        $lines = [System.Collections.Generic.List[string]](Get-Content $userIni)
        for ($i = $lines.Count - 1; $i -ge 0; $i--) {
            if ($lines[$i] -match '^(SceneCollection|SceneCollectionFile|Profile|ProfileDir)=') {
                $lines.RemoveAt($i)
            }
        }
        $lines | Set-Content -Path $userIni -Encoding ASCII
        Write-Ok "Reverted: $userIni"
    }

    # Remove the Back Office profile folder only if it looks like the
    # one we created (i.e. contains our minimal basic.ini or is empty).
    # Never touch a profile the user had before.
    Write-Step "Checking installer-created profile folder..."
    $profilePath = Join-Path $obsDir "basic\profiles\$ProfileDirName"
    if (Test-Path $profilePath) {
        $basicIni = Join-Path $profilePath 'basic.ini'
        $isOurs = $false
        if (Test-Path $basicIni) {
            $content = Get-Content $basicIni -Raw
            if ($content -match "Name=$([regex]::Escape($ProfileName))") { $isOurs = $true }
        } else {
            $isOurs = $true  # empty folder, safe to remove
        }
        if ($isOurs) {
            Remove-Item -LiteralPath $profilePath -Recurse -Force
            Write-Ok "Removed installer-created profile: $profilePath"
        } else {
            Write-Warn "Profile '$ProfileDirName' pre-existed; not removing."
        }
    }

    Write-Host ''
    Write-Warn "OBS Studio, TDR Nova, TDR Kotelnikov, and VB-CABLE were NOT uninstalled."
    Write-Warn "Use Windows Settings > Apps to remove them if desired."
}

# --- Scene collection builder ----------------------------------------------
function New-FilterObject {
    # Builds the boilerplate object OBS uses for a filter, so callers only
    # supply the fields that actually vary.
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Id,
        [Parameter(Mandatory)][string]$VersionedId,
        [hashtable]$Settings = @{},
        [bool]$Enabled = $true
    )
    return [ordered]@{
        prev_ver                = 537001985
        name                    = $Name
        uuid                    = [guid]::NewGuid().ToString()
        id                      = $Id
        versioned_id            = $VersionedId
        settings                = $Settings
        mixers                  = 255
        sync                    = 0
        flags                   = 0
        volume                  = 1.0
        balance                 = 0.5
        enabled                 = $Enabled
        muted                   = $false
        'push-to-mute'          = $false
        'push-to-mute-delay'    = 0
        'push-to-talk'          = $false
        'push-to-talk-delay'    = 0
        hotkeys                 = @{}
        deinterlace_mode        = 0
        deinterlace_field_order = 0
        monitoring_type         = 0
        private_settings        = @{}
    }
}

function Get-JsonProperty {
    # Strict-mode-safe property reader: returns $null when the property is
    # missing instead of throwing (Set-StrictMode makes a direct $obj.Prop
    # access on a missing property a terminating error).
    param([object]$Obj, [string]$Name)
    if ($null -eq $Obj) { return $null }
    foreach ($p in $Obj.PSObject.Properties) {
        if ($p.Name -eq $Name) { return $p.Value }
    }
    return $null
}

function Get-MicFilters {
    # Returns the filter list for the Mic/Aux source in a parsed scene
    # collection JSON ($json), or $null if the collection has no filters.
    #
    # Handles both on-disk layouts:
    #   1. This tool's layout - the top-level 'AuxAudioDevice1' entry is a
    #      full source object carrying its own 'filters' array.
    #   2. OBS's native layout - the top-level 'AuxAudioDevice1' entry is only
    #      a device reference (no 'filters' key), and the filter-bearing
    #      source is a real 'wasapi_input_capture' entry inside 'sources'.
    #      (This is what a fresh OBS install writes for its default scene
    #      collection, e.g. Untitled.json.)
    param([object]$json)

    # 1) Tool layout - full source object at the top level.
    $aux     = Get-JsonProperty $json 'AuxAudioDevice1'
    $filters = Get-JsonProperty $aux 'filters'
    if ($null -ne $filters) { return $filters }

    # 2) OBS-native layout - scan the sources array for the Mic/Aux source.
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

function Repair-PluginChunkData {
    # Restores correct chunk data/hashes if OBS overwrote them with defaults.
    param([string]$scenesDir)

    if (-not (Test-Path $scenesDir)) { return }

    $expected = @{
        'TDR Kotelnikov' = @{ hash = $KotelnikovChunkHash; data = $KotelnikovChunkData }
        'TDR Nova'       = @{ hash = $NovaChunkHash;       data = $NovaChunkData }
        'TDR VOS SlickEQ' = @{ hash = $SlickEqChunkHash;  data = $SlickEqChunkData }
    }

    $sceneFiles = Get-ChildItem -LiteralPath $scenesDir -Filter '*.json' -ErrorAction SilentlyContinue
    foreach ($sceneFile in $sceneFiles) {
        try {
            $json = Get-Content -LiteralPath $sceneFile.FullName -Raw | ConvertFrom-Json
        } catch {
            Write-Warn "Could not parse scene file $($sceneFile.Name): $($_.Exception.Message)"
            continue
        }
        $filters = Get-MicFilters $json
        if (-not $filters) { continue }

        $changed = $false
        foreach ($f in $filters) {
            if ($f.id -ne 'vst_filter') { continue }
            if (-not $expected.ContainsKey($f.name)) { continue }
            $current = $f.settings.chunk_data
            $expected_data = $expected[$f.name].data
            if ($sceneFile.Name -eq $LegacySceneCollectionFile -and $f.name -eq 'TDR VOS SlickEQ') {
                $expected_data = $LegacySlickEqChunkData
            }
            if ($current -ne $expected_data) {
                Write-Ok ('Restoring configured state for {0} in {1}' -f $f.name, $sceneFile.Name)
                $f.settings.chunk_data = $expected_data
                $f.settings.chunk_hash = $expected[$f.name].hash
                $changed = $true
            }
        }

        if ($changed) {
            Write-Utf8NoBom -Path $sceneFile.FullName -Content ($json | ConvertTo-Json -Depth 30)
        }
    }
}

function Build-SceneCollection([string]$vstDir) {
    $kotelnikovPath = ($vstDir + '\TDR Kotelnikov.dll').Replace('\', '/')
    $novaPath       = ($vstDir + '\TDR Nova.dll').Replace('\', '/')
    $slickEqPath    = ($vstDir + '\TDR VOS SlickEQ.dll').Replace('\', '/')

    # The new collection matches the target broadcast voice-over chain.
    # Noise Gate is included but disabled so the user can toggle it on with one click.
    $filters = @(
        # 1. Noise Suppression (RNNoise)
        (New-FilterObject -Name 'Noise Suppression' `
            -Id 'noise_suppress_filter' -VersionedId 'noise_suppress_filter_v2' `
            -Settings @{} -Enabled $true)

        # 2. Expander (gently lowers room noise and breaths between words;
        #    softer than a gate, so word endings are not chopped off).
        #    Output gain 0 dB, RMS detection and the Expander preset are OBS
        #    defaults, so they are not written.
        (New-FilterObject -Name 'Expander' `
            -Id 'expander_filter' -VersionedId 'expander_filter' `
            -Settings @{
                ratio        = 2.0
                threshold    = -50.0
                attack_time  = 2
                release_time = 200
            } -Enabled $true)

        # 3. Noise Gate (Bangla-tuned, disabled by default - left in as a quick toggle)
        (New-FilterObject -Name 'Noise Gate' `
            -Id 'noise_gate_filter' -VersionedId 'noise_gate_filter' `
            -Settings @{
                open_threshold  = -44.0
                close_threshold = -48.0
                attack_time     = 2
                hold_time       = 150
                release_time    = 80
            } -Enabled $false)

        # 4. TDR Nova (dynamic EQ)
        (New-FilterObject -Name 'TDR Nova' `
            -Id 'vst_filter' -VersionedId 'vst_filter' `
            -Settings @{
                plugin_path = $novaPath
                chunk_hash  = $NovaChunkHash
                chunk_data  = $NovaChunkData
            } -Enabled $true)

        # 5. TDR Kotelnikov (transparent mastering compressor)
        (New-FilterObject -Name 'TDR Kotelnikov' `
            -Id 'vst_filter' -VersionedId 'vst_filter' `
            -Settings @{
                plugin_path = $kotelnikovPath
                chunk_hash  = $KotelnikovChunkHash
                chunk_data  = $KotelnikovChunkData
            } -Enabled $true)

        # 6. TDR VOS SlickEQ (final tone / warmth)
        (New-FilterObject -Name 'TDR VOS SlickEQ' `
            -Id 'vst_filter' -VersionedId 'vst_filter' `
            -Settings @{
                plugin_path = $slickEqPath
                chunk_hash  = $SlickEqChunkHash
                chunk_data  = $SlickEqChunkData
            } -Enabled $true)

        # 7. Gain (+10 dB)
        (New-FilterObject -Name 'Gain' `
            -Id 'gain_filter' -VersionedId 'gain_filter' `
            -Settings @{ db = 10.0 } -Enabled $true)

        # 8. Limiter (-1 dB)
        (New-FilterObject -Name 'Limiter' `
            -Id 'limiter_filter' -VersionedId 'limiter_filter' `
            -Settings @{ threshold = -1.0 } -Enabled $true)
    )

    $micUuid  = [guid]::NewGuid().ToString()
    $deskUuid = [guid]::NewGuid().ToString()
    $sceneUuid = [guid]::NewGuid().ToString()

    $collection = [ordered]@{
        name = $SceneCollectionName
        DesktopAudioDevice1 = [ordered]@{
            prev_ver = 537001985; name = 'Desktop Audio'; uuid = $deskUuid
            id = 'wasapi_output_capture'; versioned_id = 'wasapi_output_capture'
            settings = [ordered]@{ device_id = 'default' }
            mixers = 255; sync = 0; flags = 0; volume = 1.0; balance = 0.5; enabled = $true
            muted = $false; 'push-to-mute' = $false; 'push-to-mute-delay' = 0
            'push-to-talk' = $false; 'push-to-talk-delay' = 0
            hotkeys = [ordered]@{ 'libobs.mute' = @(); 'libobs.unmute' = @(); 'libobs.push-to-mute' = @(); 'libobs.push-to-talk' = @() }
            deinterlace_mode = 0; deinterlace_field_order = 0; monitoring_type = 0; private_settings = @{}
        }
        AuxAudioDevice1 = [ordered]@{
            prev_ver = 537001985; name = 'Mic/Aux'; uuid = $micUuid
            id = 'wasapi_input_capture'; versioned_id = 'wasapi_input_capture'
            settings = [ordered]@{ device_id = 'default' }
            mixers = 255; sync = 0; flags = 0; volume = 1.0; balance = 0.5; enabled = $true
            muted = $false; 'push-to-mute' = $false; 'push-to-mute-delay' = 0
            'push-to-talk' = $false; 'push-to-talk-delay' = 0
            hotkeys = [ordered]@{ 'libobs.mute' = @(); 'libobs.unmute' = @(); 'libobs.push-to-mute' = @(); 'libobs.push-to-talk' = @() }
            deinterlace_mode = 0; deinterlace_field_order = 0; monitoring_type = 2; private_settings = @{}
            filters = $filters
        }
        sources = @(
            [ordered]@{
                prev_ver = 537001985; name = 'Scene'; uuid = $sceneUuid
                id = 'scene'; versioned_id = 'scene'
                settings = [ordered]@{ id_counter = 0; custom_size = $false; items = @() }
                mixers = 0; sync = 0; flags = 0; volume = 1.0; balance = 0.5; enabled = $true
                muted = $false; 'push-to-mute' = $false; 'push-to-mute-delay' = 0
                'push-to-talk' = $false; 'push-to-talk-delay' = 0; hotkeys = @{}
                deinterlace_mode = 0; deinterlace_field_order = 0; monitoring_type = 0
                canvas_uuid = [guid]::NewGuid().ToString(); private_settings = @{}
            }
        )
        groups = @()
        scene_order = @([ordered]@{ name = 'Scene' })
        current_scene = 'Scene'
        current_program_scene = 'Scene'
        canvases = @()
        current_transition = 'Fade'
        transition_duration = 300
        transitions = @()
        quick_transitions = @(
            [ordered]@{ name = 'Cut'; duration = 300; hotkeys = @(); id = 1; 'fade_to_black' = $false },
            [ordered]@{ name = 'Fade'; duration = 300; hotkeys = @(); id = 2; 'fade_to_black' = $false },
            [ordered]@{ name = 'Fade'; duration = 300; hotkeys = @(); id = 3; 'fade_to_black' = $true }
        )
        saved_projectors = @()
        preview_locked = $false
        scaling_enabled = $false
        scaling_level = -14
        scaling_off_x = 0.0
        scaling_off_y = 0.0
        'virtual-camera' = [ordered]@{ type2 = 3 }
        modules = [ordered]@{
            'scripts-tool' = @()
            'output-timer' = [ordered]@{
                streamTimerHours = 0; streamTimerMinutes = 0; streamTimerSeconds = 30
                recordTimerHours = 0; recordTimerMinutes = 0; recordTimerSeconds = 30
                autoStartStreamTimer = $false; autoStartRecordTimer = $false; pauseRecordTimer = $true
            }
            'auto-scene-switcher' = [ordered]@{
                interval = 300; 'non_matching_scene' = ''; switch_if_not_matching = $false
                active = $false; switches = @()
            }
            captions = [ordered]@{ source = ''; enabled = $false; lang_id = 1033; provider = 'mssapi' }
        }
        resolution = [ordered]@{ x = 1366; y = 768 }
        version = 2
    }

    return ($collection | ConvertTo-Json -Depth 30)
}

function Ensure-ObsProfile([string]$obsDir) {
    # Ensures the Back Office OBS profile exists on disk. OBS requires
    # several INI sections in basic.ini to launch without errors (notably
    # the locale-related error "Failed to find locale/en-US.ini" appears
    # if [General] is incomplete or other sections are missing).
    $profilesRoot = Join-Path $obsDir 'basic\profiles'
    $profilePath  = Join-Path $profilesRoot $ProfileDirName
    $basicIni     = Join-Path $profilePath 'basic.ini'

    if (-not (Test-Path $profilePath)) {
        Write-Step "Creating OBS profile folder: $profilePath"
        New-Item -ItemType Directory -Path $profilePath -Force | Out-Null
    }
    if (-not (Test-Path $basicIni)) {
        Write-Step "Creating default basic.ini for new profile"
        $iniContent = @"
[General]
Name=$ProfileName
Pre19Defaults=false
Pre21Defaults=false
Pre23Defaults=false
Pre24.1Defaults=false

[Output]
Mode=Simple
FilenameFormatting=%CCYY-%MM-%DD %hh-%mm-%ss
DelayEnable=false
DelaySec=20
DelayPreserve=true
Reconnect=true
RetryDelay=2
MaxRetries=25
BindIP=default
IPFamily=IPv4+IPv6
NewSocketLoopEnable=false
LowLatencyEnable=false

[Stream1]
IgnoreRecommended=false
EnableMultitrackVideo=false
MultitrackVideoMaximumAggregateBitrateAuto=true
MultitrackVideoMaximumVideoTracksAuto=true

[SimpleOutput]
FilePath=__VIDEOS_PATH__
RecFormat2=hybrid_mp4
VBitrate=2500
ABitrate=160
UseAdvanced=false
Preset=veryfast
NVENCPreset2=p5
RecQuality=Small
RecRB=false
RecRBTime=20
RecRBSize=512
RecRBPrefix=Replay
StreamAudioEncoder=aac
RecAudioEncoder=aac
RecTracks=1
StreamEncoder=x264
RecEncoder=x264

[AdvOut]
ApplyServiceSettings=true
UseRescale=false
TrackIndex=1
VodTrackIndex=2
Encoder=obs_x264
RecType=Standard
RecFilePath=__VIDEOS_PATH__
RecFormat2=hybrid_mp4
RecUseRescale=false
RecTracks=1
RecEncoder=none
FLVTrack=1
StreamMultiTrackAudioMixes=1
FFOutputToFile=true
FFFilePath=__VIDEOS_PATH__
FFExtension=mp4
FFVBitrate=2500
FFVGOPSize=250
FFUseRescale=false
FFIgnoreCompat=false
FFABitrate=160
FFAudioMixes=1
Track1Bitrate=160
Track2Bitrate=160
Track3Bitrate=160
Track4Bitrate=160
Track5Bitrate=160
Track6Bitrate=160
RecSplitFileTime=15
RecSplitFileSize=2048
RecRB=false
RecRBTime=20
RecRBSize=512
AudioEncoder=ffmpeg_aac
RecAudioEncoder=ffmpeg_aac

[Video]
BaseCX=1920
BaseCY=1080
OutputCX=1920
OutputCY=1080
FPSType=0
FPSCommon=30
FPSInt=30
FPSNum=30
FPSDen=1
ScaleType=bicubic
ColorFormat=NV12
ColorSpace=709
ColorRange=Partial
SdrWhiteLevel=300
HdrNominalPeakLevel=1000

[Audio]
SampleRate=48000
ChannelSetup=Stereo
MeterDecayRate=23.53
PeakMeterType=0

[Panels]
CookieId=
"@
        # Resolve the placeholder to the current user's Videos folder so the
        # recording path works on any PC regardless of username.
        $videosPath = [Environment]::GetFolderPath('MyVideos')
        $iniContent = $iniContent -replace '__VIDEOS_PATH__', $videosPath

        # Set-Content -Encoding ASCII avoids a UTF-8 BOM (PS 5.1 default)
        Set-Content -LiteralPath $basicIni -Value $iniContent -Encoding ASCII
    }
    Write-Ok "OBS profile ready: $ProfileName (folder: $ProfileDirName)"
}

function Build-LegacySceneCollection([string]$vstDir) {
    # The original 5-filter chain (before we added Kotelnikov, Nova, and the
    # Noise Gate). Compressor and SlickEQ use their *old* saved state; Gain
    # is +6 dB (not +10); Limiter is -3 dB (not -1). Noise Gate, Kotelnikov,
    # and Nova are NOT included in this collection - it is a true rollback.
    $slickEqPath = ($vstDir + '\TDR VOS SlickEQ.dll').Replace('\', '/')

    $filters = @(
        # 1. Noise Suppression (RNNoise) - same as the new collection
        (New-FilterObject -Name 'Noise Suppression' `
            -Id 'noise_suppress_filter' -VersionedId 'noise_suppress_filter_v2' `
            -Settings @{} -Enabled $true)

        # 2. Noise Gate (Bangla-tuned, disabled by default - left in as
        #    a one-click toggle, same as the new collection).
        (New-FilterObject -Name 'Noise Gate' `
            -Id 'noise_gate_filter' -VersionedId 'noise_gate_filter' `
            -Settings @{
                open_threshold  = -44.0
                close_threshold = -48.0
                attack_time     = 2
                hold_time       = 150
                release_time    = 80
            } -Enabled $false)

        # 3. OBS built-in Compressor (original settings)
        (New-FilterObject -Name 'Compressor' `
            -Id 'compressor_filter' -VersionedId 'compressor_filter' `
            -Settings @{
                ratio        = 3
                threshold    = -20
                attack_time  = 6
                release_time = 60
                output_gain  = 3
            } -Enabled $true)

        # 4. OBS built-in Limiter (original -3 dB)
        (New-FilterObject -Name 'Limiter' `
            -Id 'limiter_filter' -VersionedId 'limiter_filter' `
            -Settings @{ threshold = -3.0 } -Enabled $true)

        # 5. TDR VOS SlickEQ (original preset state)
        (New-FilterObject -Name 'TDR VOS SlickEQ' `
            -Id 'vst_filter' -VersionedId 'vst_filter' `
            -Settings @{
                plugin_path = $slickEqPath
                chunk_hash  = $SlickEqChunkHash
                chunk_data  = $LegacySlickEqChunkData
            } -Enabled $true)

        # 6. Gain (original +6 dB, not the new +10 dB)
        (New-FilterObject -Name 'Gain' `
            -Id 'gain_filter' -VersionedId 'gain_filter' `
            -Settings @{ db = 6.0 } -Enabled $true)
    )

    $micUuid  = [guid]::NewGuid().ToString()
    $deskUuid = [guid]::NewGuid().ToString()
    $sceneUuid = [guid]::NewGuid().ToString()

    $collection = [ordered]@{
        name = $LegacySceneCollectionName
        DesktopAudioDevice1 = [ordered]@{
            prev_ver = 537001985; name = 'Desktop Audio'; uuid = $deskUuid
            id = 'wasapi_output_capture'; versioned_id = 'wasapi_output_capture'
            settings = [ordered]@{ device_id = 'default' }
            mixers = 255; sync = 0; flags = 0; volume = 1.0; balance = 0.5; enabled = $true
            muted = $false; 'push-to-mute' = $false; 'push-to-mute-delay' = 0
            'push-to-talk' = $false; 'push-to-talk-delay' = 0
            hotkeys = [ordered]@{ 'libobs.mute' = @(); 'libobs.unmute' = @(); 'libobs.push-to-mute' = @(); 'libobs.push-to-talk' = @() }
            deinterlace_mode = 0; deinterlace_field_order = 0; monitoring_type = 0; private_settings = @{}
        }
        AuxAudioDevice1 = [ordered]@{
            prev_ver = 537001985; name = 'Mic/Aux'; uuid = $micUuid
            id = 'wasapi_input_capture'; versioned_id = 'wasapi_input_capture'
            settings = [ordered]@{ device_id = 'default' }
            mixers = 255; sync = 0; flags = 0; volume = 1.0; balance = 0.5; enabled = $true
            muted = $false; 'push-to-mute' = $false; 'push-to-mute-delay' = 0
            'push-to-talk' = $false; 'push-to-talk-delay' = 0
            hotkeys = [ordered]@{ 'libobs.mute' = @(); 'libobs.unmute' = @(); 'libobs.push-to-mute' = @(); 'libobs.push-to-talk' = @() }
            deinterlace_mode = 0; deinterlace_field_order = 0; monitoring_type = 2; private_settings = @{}
            filters = $filters
        }
        sources = @(
            [ordered]@{
                prev_ver = 537001985; name = 'Scene'; uuid = $sceneUuid
                id = 'scene'; versioned_id = 'scene'
                settings = [ordered]@{ id_counter = 0; custom_size = $false; items = @() }
                mixers = 0; sync = 0; flags = 0; volume = 1.0; balance = 0.5; enabled = $true
                muted = $false; 'push-to-mute' = $false; 'push-to-mute-delay' = 0
                'push-to-talk' = $false; 'push-to-talk-delay' = 0; hotkeys = @{}
                deinterlace_mode = 0; deinterlace_field_order = 0; monitoring_type = 0
                canvas_uuid = [guid]::NewGuid().ToString(); private_settings = @{}
            }
        )
        groups = @()
        scene_order = @([ordered]@{ name = 'Scene' })
        current_scene = 'Scene'
        current_program_scene = 'Scene'
        canvases = @()
        current_transition = 'Fade'
        transition_duration = 300
        transitions = @()
        quick_transitions = @(
            [ordered]@{ name = 'Cut'; duration = 300; hotkeys = @(); id = 1; 'fade_to_black' = $false },
            [ordered]@{ name = 'Fade'; duration = 300; hotkeys = @(); id = 2; 'fade_to_black' = $false },
            [ordered]@{ name = 'Fade'; duration = 300; hotkeys = @(); id = 3; 'fade_to_black' = $true }
        )
        saved_projectors = @()
        preview_locked = $false
        scaling_enabled = $false
        scaling_level = -14
        scaling_off_x = 0.0
        scaling_off_y = 0.0
        'virtual-camera' = [ordered]@{ type2 = 3 }
        modules = [ordered]@{
            'scripts-tool' = @()
            'output-timer' = [ordered]@{
                streamTimerHours = 0; streamTimerMinutes = 0; streamTimerSeconds = 30
                recordTimerHours = 0; recordTimerMinutes = 0; recordTimerSeconds = 30
                autoStartStreamTimer = $false; autoStartRecordTimer = $false; pauseRecordTimer = $true
            }
            'auto-scene-switcher' = [ordered]@{
                interval = 300; 'non_matching_scene' = ''; switch_if_not_matching = $false
                active = $false; switches = @()
            }
            captions = [ordered]@{ source = ''; enabled = $false; lang_id = 1033; provider = 'mssapi' }
        }
        resolution = [ordered]@{ x = 1366; y = 768 }
        version = 2
    }

    return ($collection | ConvertTo-Json -Depth 30)
}

function Update-UserIni([string]$obsDir) {
    $userIni = Join-Path $obsDir 'user.ini'
    $basicSection = "[Basic]"
    $lines = [System.Collections.Generic.List[string]]::new()
    if (Test-Path $userIni) {
        foreach ($l in Get-Content $userIni) { $lines.Add($l) }
    }

    # The "Back Office" (new) collection is the default active one. The
    # "Back Office (Old)" collection is also written to disk and will
    # appear in the Scene Collection dropdown automatically - the user
    # can switch with one click.
    $set = @{
        'Profile'             = $ProfileName
        'ProfileDir'          = $ProfileDirName
        'SceneCollection'     = $SceneCollectionName
        'SceneCollectionFile' = $SceneCollectionFile
    }

    $basicIdx = -1
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i].Trim() -eq $basicSection) { $basicIdx = $i; break }
    }
    if ($basicIdx -lt 0) {
        $lines.Add('')
        $basicIdx = $lines.Count
        $lines.Insert($basicIdx, $basicSection)
        $basicIdx++
    }

    foreach ($k in $set.Keys) {
        $pattern = '^' + [regex]::Escape($k) + '='
        $replaced = $false
        for ($i = $basicIdx; $i -lt $lines.Count; $i++) {
            if ($lines[$i] -match '^\[' -and $i -ne $basicIdx) { break }
            if ($lines[$i] -match $pattern) {
                $lines[$i] = "$k=$($set[$k])"
                $replaced = $true
                break
            }
        }
        if (-not $replaced) {
            $insertAt = $basicIdx
            for ($i = $basicIdx; $i -lt $lines.Count; $i++) {
                if ($lines[$i] -match '^\[' -and $i -ne $basicIdx) { $insertAt = $i; break }
                $insertAt = $i + 1
            }
            $lines.Insert($insertAt, "$k=$($set[$k])")
        }
    }

    # Keep the Audio Mixer horizontal (OBS can default to vertical after a
    # fresh install).
    $bw = -1
    for ($i = 0; $i -lt $lines.Count; $i++) { if ($lines[$i].Trim() -eq '[BasicWindow]') { $bw = $i; break } }
    if ($bw -lt 0) {
        $lines.Add('')
        $lines.Add('[BasicWindow]')
        $lines.Add('VerticalVolControl=false')
    } else {
        $done = $false
        for ($i = $bw + 1; $i -lt $lines.Count; $i++) {
            if ($lines[$i] -match '^\[') { break }
            if ($lines[$i] -match '^VerticalVolControl=') { $lines[$i] = 'VerticalVolControl=false'; $done = $true; break }
        }
        if (-not $done) { $lines.Insert($bw + 1, 'VerticalVolControl=false') }
    }

    $lines | Set-Content -Path $userIni -Encoding ASCII
}

# --- VB-Cable ---------------------------------------------------------------
function Test-VBCableInstalled {
    $keys = @(
        'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\VB:VBCABLE {87459874-1236-4469}',
        'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\VB:VBCABLE {87459874-1236-4469}'
    )
    foreach ($k in $keys) {
        if (Test-Path $k) { return $true }
    }
    $dev = Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
        Where-Object { $_.FriendlyName -match 'VB-Audio Virtual Cable|CABLE Input|CABLE Output' } |
        Select-Object -First 1
    if ($dev) { return $true }
    return $false
}

# --- Win32 Native Window & Click Helper for automated driver setup ---
try {
    Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.Runtime.InteropServices;

public class Win32Window {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool EnumChildWindows(IntPtr hWndParent, EnumWindowsProc lpEnumFunc, IntPtr lParam);

    [DllImport("user32.dll", CharSet = CharSet.Auto, SetLastError = true)]
    public static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);

    [DllImport("user32.dll")]
    public static extern IntPtr SendMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);

    public const uint BM_CLICK = 0x00F5;
}
"@ -ErrorAction SilentlyContinue
} catch {}

function Invoke-VBCableSilent([string]$exePath) {
    # VB-Audio's setup has a documented silent mode: -i (install) -h (hidden).
    Write-Step 'Installing the VB-CABLE driver silently...'
    $proc = Start-Process -FilePath $exePath -ArgumentList '-i', '-h' -WorkingDirectory (Split-Path $exePath) -PassThru
    if (-not $proc.WaitForExit(120000)) {
        Write-Warn 'VB-CABLE setup did not finish in 2 minutes; stopping it.'
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        return $false
    }
    for ($i = 0; $i -lt 10; $i++) {
        if (Test-VBCableInstalled) { return $true }
        Start-Sleep -Seconds 1
    }
    return $false
}

function Invoke-VBCableSetup {
    # Installs the VB-CABLE driver and auto-clicks the 'Install Driver' button
    # using native Win32 messages (BM_CLICK) so no manual clicking is required.
    # Also handles Error 1072 (service marked for deletion) by flushing audio handles.
    param([string]$exePath)

    if (-not (Test-Path $exePath)) {
        throw "VB-CABLE setup not found: $exePath"
    }

    $driverDir = Split-Path $exePath
    $is64 = [Environment]::Is64BitOperatingSystem
    $infName = if ($is64) { 'vbMmeCable64_win10.inf' } else { 'vbMmeCable_win7.inf' }
    $infPath = Join-Path $driverDir $infName

    if (Test-VBCableInstalled) {
        Write-Ok 'VB-CABLE driver is already active.'
        return
    }

    # Silent first: VB-Audio's setup with -i -h shows no windows at all.
    if (Invoke-VBCableSilent $exePath) {
        Write-Ok 'VB-CABLE driver installed.'
        try { Restart-Service -Name AudioEndpointBuilder, Audiosrv -Force -ErrorAction SilentlyContinue } catch {}
        return
    }
    Write-Warn 'Silent install did not finish; opening the VB-CABLE setup instead...'

    # Ensure no lingering handles are holding the service in DELETE_PENDING (Error 1072)
    $scStatus = & sc.exe query VBAudioVACMME 2>&1 | Out-String
    if ($scStatus -match '1072|marked for deletion|STOP_PENDING|DELETE_PENDING') {
        Write-Step 'Flushing audio services to clear pending driver deletion...'
        Restart-Service -Name AudioEndpointBuilder, Audiosrv -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 3
    }

    Write-Step "Launching VB-CABLE setup and auto-clicking 'Install Driver'..."
    $proc = Start-Process -FilePath $exePath -Verb RunAs -PassThru

    $deadline = (Get-Date).AddSeconds(30)
    $clickedInstall = $false
    $encounteredError1072 = $false

    while ((Get-Date) -lt $deadline -and -not $proc.HasExited) {
        Start-Sleep -Milliseconds 400

        # Win32 EnumWindows to find setup and dialogs
        try {
            [Win32Window]::EnumWindows({
                param([IntPtr]$topHwnd, [IntPtr]$lParam)
                $sbTitle = New-Object System.Text.StringBuilder 256
                [Win32Window]::GetWindowText($topHwnd, $sbTitle, 256) | Out-Null
                $title = $sbTitle.ToString()

                if ($title -match 'VB-Audio|VBCABLE|Installation') {
                    # Bring window to foreground to accept inputs
                    [Win32Window]::SetForegroundWindow($topHwnd) | Out-Null

                    # Enumerate child controls
                    [Win32Window]::EnumChildWindows($topHwnd, {
                        param([IntPtr]$childHwnd, [IntPtr]$cParam)
                        $sbChild = New-Object System.Text.StringBuilder 256
                        [Win32Window]::GetWindowText($childHwnd, $sbChild, 256) | Out-Null
                        $cText = $sbChild.ToString()

                        # Click "Install Driver"
                        if ($cText -match 'Install Driver' -and -not $clickedInstall) {
                            [Win32Window]::SendMessage($childHwnd, [Win32Window]::BM_CLICK, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
                            $clickedInstall = $true
                            Write-Ok "Auto-clicked 'Install Driver' button!"
                        }

                        # Check for Error 1072 dialog text
                        if ($cText -match '1072|0x00000430') {
                            $encounteredError1072 = $true
                        }

                        # Dismiss any confirmation or error popup ('OK' or 'Close')
                        if ($cText -eq 'OK' -or $cText -eq 'Close') {
                            [Win32Window]::SendMessage($childHwnd, [Win32Window]::BM_CLICK, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
                        }
                        return $true
                    }, [IntPtr]::Zero) | Out-Null
                }
                return $true
            }, [IntPtr]::Zero) | Out-Null
        } catch {}
    }

    # If Error 1072 occurred, flush audio services and retry setup once
    if ($encounteredError1072) {
        Write-Warn 'Encountered temporary Error 1072. Flushing audio services and retrying...'
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        Restart-Service -Name AudioEndpointBuilder, Audiosrv -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 3

        Write-Step 'Retrying VB-CABLE setup...'
        $proc2 = Start-Process -FilePath $exePath -Verb RunAs -PassThru
        $deadline2 = (Get-Date).AddSeconds(20)
        while ((Get-Date) -lt $deadline2 -and -not $proc2.HasExited) {
            Start-Sleep -Milliseconds 400
            try {
                [Win32Window]::EnumWindows({
                    param([IntPtr]$topHwnd, [IntPtr]$lParam)
                    $sbTitle = New-Object System.Text.StringBuilder 256
                    [Win32Window]::GetWindowText($topHwnd, $sbTitle, 256) | Out-Null
                    $title = $sbTitle.ToString()

                    if ($title -match 'VB-Audio|VBCABLE|Installation') {
                        [Win32Window]::EnumChildWindows($topHwnd, {
                            param([IntPtr]$childHwnd, [IntPtr]$cParam)
                            $sbChild = New-Object System.Text.StringBuilder 256
                            [Win32Window]::GetWindowText($childHwnd, $sbChild, 256) | Out-Null
                            $cText = $sbChild.ToString()

                            if ($cText -match 'Install Driver') {
                                [Win32Window]::SendMessage($childHwnd, [Win32Window]::BM_CLICK, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
                            }
                            if ($cText -eq 'OK' -or $cText -eq 'Close') {
                                [Win32Window]::SendMessage($childHwnd, [Win32Window]::BM_CLICK, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
                            }
                            return $true
                        }, [IntPtr]::Zero) | Out-Null
                    }
                    return $true
                }, [IntPtr]::Zero) | Out-Null
            } catch {}
        }
    }

    # Refresh audio endpoints so Windows immediately enumerates CABLE Input
    try {
        Restart-Service -Name AudioEndpointBuilder, Audiosrv -Force -ErrorAction SilentlyContinue
    } catch {}
}

function Install-VBCable {
    if ([Environment]::Is64BitOperatingSystem) {
        Invoke-VBCableSetup $VbCableSetup64
    } else {
        Invoke-VBCableSetup $VbCableSetup32
    }

    Start-Sleep -Seconds 3
    if (-not (Test-VBCableInstalled)) {
        Write-Warn 'VB-CABLE was installed, but Windows may need a reboot before it appears.'
        Write-Warn 'The monitoring device will be re-applied after reboot if you re-run this tool.'
    }
}

function Get-CableInputDeviceId {
    $ep = Get-PnpDevice -Class AudioEndpoint -PresentOnly -ErrorAction SilentlyContinue |
        Where-Object { $_.FriendlyName -match '^CABLE Input' } |
        Select-Object -First 1
    if (-not $ep) { return $null }
    if ($ep.InstanceId -match 'SWD\\MMDEVAPI\\(.+)$') {
        return $Matches[1].ToLowerInvariant()
    }
    return $null
}

function Wait-CableInputDevice {
    param([int]$TimeoutSec = 60)

    $start   = Get-Date
    $restart = $false
    $attempt = 0
    while (((Get-Date) - $start).TotalSeconds -lt $TimeoutSec) {
        $id = Get-CableInputDeviceId
        if ($id) { return $id }
        $attempt++
        if (-not $restart -and $attempt -ge 4) {
            Write-Step "  Restarting Windows Audio service to enumerate CABLE Input..."
            try {
                Stop-Service  -Name Audiosrv -Force -ErrorAction SilentlyContinue
                Start-Service -Name Audiosrv     -ErrorAction SilentlyContinue
                $restart = $true
            } catch {
                Write-Warn "  Could not restart Audiosrv: $($_.Exception.Message)"
            }
        }
        Start-Sleep -Seconds 3
    }
    return $null
}

function Set-ObsMonitoringDevice([string]$obsDir) {
    $profileDir = Get-ActiveProfileDir $obsDir
    if (-not $profileDir) {
        Write-Warn 'Could not determine the active OBS profile; monitoring device not set.'
        return
    }
    $basicIni = Join-Path $obsDir "basic\profiles\$profileDir\basic.ini"
    if (-not (Test-Path $basicIni)) {
        Write-Warn "Profile basic.ini not found: $basicIni"
        return
    }

    $deviceId = Wait-CableInputDevice -TimeoutSec 60
    if (-not $deviceId) {
        Write-Warn 'CABLE Input device not detected after waiting. Monitoring device was NOT set.'
        Write-Warn 'Re-run this tool after a reboot, or set it manually in OBS Settings > Audio > Advanced.'
        return
    }

    $lines = [System.Collections.Generic.List[string]](Get-Content $basicIni)
    $audioIdx = -1
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i].Trim() -eq '[Audio]') { $audioIdx = $i; break }
    }
    if ($audioIdx -lt 0) {
        $lines.Add('')
        $audioIdx = $lines.Count
        $lines.Insert($audioIdx, '[Audio]')
        $audioIdx++
    }

    $set = @{
        'MonitoringDeviceId'   = $deviceId
        'MonitoringDeviceName' = 'CABLE Input (VB-Audio Virtual Cable)'
    }
    foreach ($k in $set.Keys) {
        $pattern = '^' + [regex]::Escape($k) + '='
        $replaced = $false
        for ($i = $audioIdx; $i -lt $lines.Count; $i++) {
            if ($lines[$i] -match '^\[' -and $i -ne $audioIdx) { break }
            if ($lines[$i] -match $pattern) {
                $lines[$i] = "$k=$($set[$k])"
                $replaced = $true
                break
            }
        }
        if (-not $replaced) {
            $insertAt = $audioIdx
            for ($i = $audioIdx; $i -lt $lines.Count; $i++) {
                if ($lines[$i] -match '^\[' -and $i -ne $audioIdx) { $insertAt = $i; break }
                $insertAt = $i + 1
            }
            $lines.Insert($insertAt, "$k=$($set[$k])")
        }
    }
    $lines | Set-Content -Path $basicIni -Encoding ASCII

    $verify = Get-Content $basicIni | Select-String -Pattern '^MonitoringDeviceId='
    if ($verify -and $verify.Line -match [regex]::Escape($deviceId)) {
        Write-Ok "OBS monitoring device set to CABLE Input in profile '$profileDir'."
    } else {
        Write-Fail "Wrote MonitoringDeviceId but verification failed. File: $basicIni"
    }
}

# --- OBS installer ---------------------------------------------------------
function Get-ObsExePath {
    $candidates = @(
        "$env:ProgramFiles\obs-studio\bin\64bit\obs64.exe",
        "${env:ProgramFiles(x86)}\obs-studio\bin\32bit\obs32.exe"
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) { return $c }
    }
    $proc = Get-Process obs64, obs32 -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($proc) { return $proc.Path }
    return $null
}

function Get-ObsInstallerUrl {
    # 1. github.com/.../releases/latest redirects to the newest tag. This is a
    #    normal page, not the API, so it has no 60-an-hour limit.
    try {
        $req = [System.Net.HttpWebRequest]::Create('https://github.com/obsproject/obs-studio/releases/latest')
        $req.AllowAutoRedirect = $false
        $req.UserAgent = 'OBS-Mic-Filter-Tool'
        $resp = $req.GetResponse()
        $loc = $resp.Headers['Location']
        $resp.Close()
        if ($loc -match '/tag/([^/]+)$') {
            $tag = $Matches[1]
            return [pscustomobject]@{
                Url    = "https://github.com/obsproject/obs-studio/releases/download/$tag/OBS-Studio-$tag-Windows-x64-Installer.exe"
                Sha256 = $null
                Source = 'github-release'
            }
        }
    } catch {
        Write-Warn "Could not read the latest OBS release: $($_.Exception.Message)"
    }

    $apiUrl = 'https://api.github.com/repos/obsproject/obs-studio/releases/latest'
    $headers = @{ 'User-Agent' = 'OBS-Mic-Filter-Tool'; 'Accept' = 'application/vnd.github+json' }
    try {
        $release = Invoke-RestMethod -Uri $apiUrl -TimeoutSec 30 -Headers $headers
        $asset = $release.assets | Where-Object {
            $_.name -match '^OBS-Studio-.*-Windows-x64-Installer\.exe$'
        } | Select-Object -First 1
        if ($asset) {
            return [pscustomobject]@{
                Url    = $asset.browser_download_url
                Sha256 = ($asset.digest -replace '^sha256:', '').ToLowerInvariant()
                Source = 'github'
            }
        }
    } catch {
        Write-Warn "Could not query GitHub releases: $($_.Exception.Message)"
    }

    try {
        $page = Invoke-WebRequest -Uri 'https://obsproject.com/download' -UseBasicParsing -TimeoutSec 30
        $match = [regex]::Match($page.Content, 'href="([^"]*OBS-Studio-[^"]*Windows-x64-Installer\.exe)"')
        if ($match.Success) {
            $url = $match.Groups[1].Value
            if ($url -notmatch '^https?://') { $url = "https://obsproject.com$url" }
            return [pscustomobject]@{
                Url    = $url
                Sha256 = $null
                Source = 'scrape'
            }
        }
    } catch {
        Write-Warn "Could not read download page: $($_.Exception.Message)"
    }

    return [pscustomobject]@{
        Url    = 'https://cdn-fastly.obsproject.com/downloads/OBS-Studio-32.2.1-Windows-x64-Installer.exe'
        Sha256 = $null
        Source = 'fallback'
    }
}

function Stop-ObsFileLockers {
    # The OBS installer stops with exit code 6 when another program still has
    # OBS files loaded. Usually that's a browser's camera helper process that
    # loaded the OBS Virtual Camera while listing cameras. Those helpers are
    # safe to stop (the browser restarts them when a site needs the camera).
    # Other apps are only named, so the user can close them.
    $others = @()
    foreach ($p in Get-Process -ErrorAction SilentlyContinue) {
        if ($p.Id -eq $PID -or $p.Name -match '^obs(64|32)$') { continue }
        $hit = $null
        try {
            $hit = $p.Modules | Where-Object { $_.FileName -match '\\obs-studio(\.deleteme[^\\]*)?\\' } | Select-Object -First 1
        } catch { continue }
        if (-not $hit) { continue }
        $cmd = ''
        try { $cmd = (Get-CimInstance Win32_Process -Filter "ProcessId=$($p.Id)" -ErrorAction Stop).CommandLine } catch {}
        if ($cmd -match '--type=utility' -and $cmd -match 'video_capture') {
            Write-Step "Closing $($p.Name)'s camera helper (it has the OBS Virtual Camera loaded)..."
            try { Stop-Process -Id $p.Id -Force -ErrorAction Stop } catch {}
        } else {
            $others += $p.Name
        }
    }
    if ($others) {
        $names = ($others | Sort-Object -Unique) -join ', '
        Write-Warn "These apps still use the OBS Virtual Camera and may block the install: $names"
    }
    Start-Sleep -Milliseconds 500
}

function Remove-ObsLeftovers {
    # Folders an earlier uninstall renamed because files were in use.
    Get-ChildItem -Path $env:ProgramFiles -Directory -Filter 'obs-studio.deleteme*' -ErrorAction SilentlyContinue |
        ForEach-Object { Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue }
}

function Prepare-ObsInstallDir {
    # Unregisters the virtual camera DLL and moves any in-use files out of the way
    # so the installer will NEVER fail with "Files modified by the installer are
    # currently in use" (exit code 6) or silently abort.
    $obsRoot = "$env:ProgramFiles\obs-studio"
    if (Test-Path $obsRoot) {
        Write-Step 'Preparing OBS installation directory (clearing file locks)...'
        $vcam = Join-Path $obsRoot 'data\obs-plugins\win-dshow\obs-virtualcam-module64.dll'
        if (Test-Path $vcam) {
            try {
                Start-Process regsvr32.exe -ArgumentList "/u /s `"$vcam`"" -Wait -ErrorAction SilentlyContinue
            } catch {}
        }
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
    }
}

function Move-InUseObsHooks {
    # OBS Game Capture loads graphics-hook64.dll (from ProgramData) into the
    # app it captured, and it stays loaded until that app closes. The OBS
    # installer wants to replace that file and stops with exit code 6 when it
    # can't. A loaded DLL can't be overwritten but it can be renamed, so move
    # it aside; the installer then writes a fresh copy and the app keeps running.
    $hookDir = Join-Path $env:ProgramData 'obs-studio-hook'
    if (-not (Test-Path $hookDir)) { return }
    # Copies moved aside last time that are free now.
    Get-ChildItem $hookDir -File -Filter '*.inuse-*' -ErrorAction SilentlyContinue |
        ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
    Get-ChildItem $hookDir -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -notmatch '\.inuse-' } | ForEach-Object {
        $locked = $false
        try { [IO.File]::Open($_.FullName, 'Open', 'ReadWrite', 'None').Close() } catch { $locked = $true }
        if ($locked) {
            $new = "$($_.Name).inuse-$(Get-Random)"
            try {
                Rename-Item -LiteralPath $_.FullName -NewName $new -Force -ErrorAction Stop
                Write-Step "Moved aside an OBS file another app still has open: $($_.Name)"
            } catch {
                Write-Warn "Could not move $($_.Name) aside: $($_.Exception.Message)"
            }
        }
    }
}

function Get-ObsLockerNames {
    # Programs (other than OBS) that have any OBS file loaded.
    $names = foreach ($p in Get-Process -ErrorAction SilentlyContinue) {
        if ($p.Id -eq $PID -or $p.Name -match '^obs(64|32)$') { continue }
        try {
            if ($p.Modules | Where-Object { $_.FileName -match '\\obs-studio(-hook|\.deleteme[^\\]*)?\\' } | Select-Object -First 1) { $p.Name }
        } catch {}
    }
    @($names | Sort-Object -Unique)
}

function Get-ObsInstaller {
    # Returns the path of a verified OBS installer, downloading it as fast as
    # possible: winget first (SHA256-checked, and instant when winget already
    # has it cached), then GitHub's release download (no API, so no rate limit).
    $dir = Join-Path $env:TEMP 'obs-installer'
    New-Item -ItemType Directory -Path $dir -Force | Out-Null

    $wg = $null
    try { $wg = Get-Command winget -ErrorAction Stop } catch {}
    if ($wg) {
        Write-Step 'Downloading OBS Studio with winget (checksum verified)...'
        Get-ChildItem $dir -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
        & winget download --id OBSProject.OBSStudio --exact --download-directory $dir `
            --accept-source-agreements --accept-package-agreements --skip-license --disable-interactivity 2>&1 |
            ForEach-Object { $t = "$_".Trim(); if ($t -and $t -notmatch '^[\-\\|/ ]+$|[\u2580-\u259F]') { Write-Host "  $t" -ForegroundColor DarkGray } }
        $exe = Get-ChildItem $dir -File -Filter '*.exe' -ErrorAction SilentlyContinue | Sort-Object Length -Descending | Select-Object -First 1
        if ($exe -and $exe.Length -gt 10MB) {
            Write-Ok "Downloaded installer ($([math]::Round($exe.Length/1MB,1)) MB, checksum verified by winget)"
            return $exe.FullName
        }
        Write-Warn 'winget could not download OBS; trying GitHub directly...'
    }

    $info = Get-ObsInstallerUrl
    Write-Step "  source : $($info.Source)"
    Write-Step "  url    : $($info.Url)"
    $installer = Join-Path $dir 'OBS-Studio-Setup.exe'
    try {
        Save-UrlWithProgress -Url $info.Url -Destination $installer
    } catch {
        throw "Download failed: $($_.Exception.Message)"
    }
    if (-not (Test-Path $installer) -or (Get-Item $installer).Length -lt 10MB) {
        throw 'Downloaded file looks invalid (too small).'
    }
    Write-Ok "Downloaded installer ($([math]::Round((Get-Item $installer).Length/1MB,1)) MB)"
    if ($info.Sha256) {
        $actual = Get-FileSha256 $installer
        if ($actual -ne $info.Sha256) {
            Remove-Item $installer -Force -ErrorAction SilentlyContinue
            throw "Installer SHA256 mismatch. Expected $($info.Sha256), got $actual."
        }
        Write-Ok 'SHA256 verified.'
    } else {
        # No published hash: require a valid publisher signature instead.
        $sig = Get-AuthenticodeSignature -FilePath $installer
        if ($sig.Status -ne 'Valid') {
            Remove-Item $installer -Force -ErrorAction SilentlyContinue
            throw "The downloaded installer is not validly signed ($($sig.Status))."
        }
        Write-Ok "Signature verified: $($sig.SignerCertificate.GetNameInfo('SimpleName', $false))"
    }
    return $installer
}

function Install-Obs {
    $installer = Get-ObsInstaller

    # Free every OBS file other apps hold, so the installer can't stop on them.
    Stop-ObsFileLockers
    Move-InUseObsHooks
    Remove-ObsLeftovers
    Prepare-ObsInstallDir

    Write-Step 'Installing OBS Studio silently...'
    $proc = Start-Process -FilePath $installer -ArgumentList '/S' -Verb RunAs -PassThru
    $proc.WaitForExit()
    if ($proc.ExitCode -ne 0) {
        Write-Warn "OBS installer exit code: $($proc.ExitCode)"
    }

    # Wait up to 45 seconds for obs64.exe to be unpacked onto disk
    $exe = $null
    $deadline = (Get-Date).AddSeconds(45)
    while ((Get-Date) -lt $deadline) {
        $exe = Get-ObsExePath
        if ($exe) { break }
        Start-Sleep -Seconds 1
    }
    if (-not $exe) {
        if ($proc.ExitCode -eq 6) {
            $who = Get-ObsLockerNames
            $list = if ($who) { " Close these apps, then try again: $($who -join ', ')." } else { ' Restart Windows, then try again.' }
            throw "The OBS installer stopped because another app still uses OBS files.$list"
        }
        throw "The OBS installer finished (exit code $($proc.ExitCode)) but obs64.exe was not found."
    }
    Remove-Item (Split-Path $installer) -Recurse -Force -ErrorAction SilentlyContinue
    return $exe
}

function Stop-Obs {
    $procs = Get-Process obs64, obs32 -ErrorAction SilentlyContinue
    if (-not $procs) {
        Write-Ok 'OBS Studio is not running.'
        return
    }
    Write-Step 'Closing OBS Studio (so it does not overwrite the new settings)...'
    # Ask again every second: a window that is still loading, or a first-run
    # wizard on top of the main window, ignores the first request.
    $deadline = (Get-Date).AddSeconds(15)
    while ((Get-Date) -lt $deadline) {
        $open = @(Get-Process obs64, obs32 -ErrorAction SilentlyContinue)
        if ($open.Count -eq 0) { break }
        foreach ($p in $open) { try { $p.CloseMainWindow() | Out-Null } catch { } }
        Start-Sleep -Seconds 1
    }
    $still = Get-Process obs64, obs32 -ErrorAction SilentlyContinue
    if ($still) {
        Write-Warn 'OBS did not exit cleanly; force-closing it.'
        $still | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 2
        # We closed it on purpose, so do not let OBS offer Safe Mode (which
        # hides plugins) on the next start.
        Remove-Item -Path (Join-Path (Get-ObsConfigDir) '.sentinel\run_*') -Force -ErrorAction SilentlyContinue
    }
    Write-Ok 'OBS Studio closed.'
}

function Test-ObsLoaded {
    # True once an OBS started after $Since has loaded the Back Office filters
    # with the Back Office profile (read from OBS's own log and user.ini).
    param([string]$obsDir, [datetime]$Since, [int]$TimeoutSec = 45)
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Seconds 1
        $log = Get-ChildItem -Path (Join-Path $obsDir 'logs\*.txt') -ErrorAction SilentlyContinue |
            Where-Object { $_.CreationTime -ge $Since } | Sort-Object CreationTime | Select-Object -Last 1
        if (-not $log) { continue }
        # "Back Office (Old)" has no Kotelnikov, so this line proves the new chain.
        $chain   = Select-String -LiteralPath $log.FullName -Pattern "filter: 'TDR Kotelnikov'" -SimpleMatch -Quiet
        $userIni = @(Get-Content -LiteralPath (Join-Path $obsDir 'user.ini') -ErrorAction SilentlyContinue)
        if ($chain -and ($userIni -contains "Profile=$ProfileName") -and
            ($userIni -contains "SceneCollection=$SceneCollectionName")) { return $true }
    }
    return $false
}

function Write-ObsConfig([string]$obsDir, [string]$vstDir) {
    # Writes everything OBS reads at startup. OBS must be closed: it saves its
    # own copy when it exits and would undo these files.
    $scenesDir = Join-Path $obsDir 'basic\scenes'
    # --- Write the scene collections -------------------------------------------
    Write-Step 'Writing scene collections...'
    if (-not (Test-Path $scenesDir)) {
        New-Item -ItemType Directory -Path $scenesDir -Force | Out-Null
    }

    # 1. New collection (default, active) - 8 filters, all 3 VSTs.
    $newJson = Build-SceneCollection $vstDir
    $newDest = Join-Path $scenesDir $SceneCollectionFile
    Write-Utf8NoBom -Path $newDest -Content $newJson
    Write-Ok "Scene collection (new, default) written: $newDest"

    # 2. Legacy collection (5-filter original chain, kept for rollback).
    $oldJson = Build-LegacySceneCollection $vstDir
    $oldDest = Join-Path $scenesDir $LegacySceneCollectionFile
    Write-Utf8NoBom -Path $oldDest -Content $oldJson
    Write-Ok "Scene collection (legacy)        written: $oldDest"

    # --- Defensive: re-apply correct VST plugin states and bypass hash validation
    Write-Step 'Re-applying configured VST plugin states (defensive)...'
    Repair-PluginChunkData -scenesDir $scenesDir

    Write-Step 'Ensuring OBS profile exists...'
    Ensure-ObsProfile $obsDir

    Write-Step 'Activating profile and scene collection in OBS...'
    Update-UserIni $obsDir
    Write-Ok 'user.ini updated - profile and collection will be active on next OBS start.'

    # --- OBS Monitoring Device = CABLE Input (last, just before OBS starts) ----
    Write-Step 'Setting OBS monitoring device to CABLE Input (advanced audio)...'
    Set-ObsMonitoringDevice $obsDir
}

function Restart-Obs([string]$obsDir, [string]$vstDir) {
    # Always ends with a freshly started OBS that shows the new profile. If OBS
    # was opened while this tool was working, it still holds the old settings
    # and saves them on exit, so close it first and write the files again.
    $exe = Get-ObsExePath
    if (-not $exe) {
        Write-Warn 'Could not find OBS Studio executable to relaunch it.'
        Write-Warn 'Please open OBS Studio manually.'
        return
    }
    foreach ($attempt in 1, 2) {
        if (Get-Process obs64, obs32 -ErrorAction SilentlyContinue) {
            Stop-Obs
            Write-ObsConfig $obsDir $vstDir
        }
        Write-Step "Launching OBS Studio: $exe"
        $since = Get-Date
        Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe)
        if (Test-ObsLoaded -obsDir $obsDir -Since $since) {
            Write-Ok "OBS Studio restarted. Profile and scenes '$ProfileName' are loaded with all filters."
            return
        }
        if ($attempt -eq 1) { Write-Warn 'OBS did not load the new profile yet; closing and opening it once more...' }
    }
    Write-Warn "Could not confirm the new profile. In OBS pick Profile > $ProfileName and Scene Collection > $SceneCollectionName."
}

# --------------------------------------------------------------------------
Write-Host '============================================' -ForegroundColor Magenta
Write-Host '  Back Office Mic Filter - OBS Setup Tool'    -ForegroundColor Magenta
Write-Host '============================================' -ForegroundColor Magenta
$os = Get-WindowsVersionInfo
Write-Host ("  Detected: {0} ({1}, build {2})" -f $os.Name, $os.Arch, $os.Build) -ForegroundColor DarkGray
Write-Host ''

# --- Dry run ----------------------------------------------------------------
if ($DryRun) {
    Write-Warn 'DRY RUN - no changes will be made.'
    Write-Host ''
    $vstDir = Resolve-VstInstallPath
    Write-Step "Would install VST2 .dlls into: $vstDir"
    Write-Step "Would install VST2 .dlls into: $vstDir"
    Write-Step 'Building scene collection JSON previews...'

    foreach ($pair in @(
        @{ Label = 'NEW (default)'; Name = $SceneCollectionName;    Builder = { param($d) Build-SceneCollection $d } },
        @{ Label = 'LEGACY';        Name = $LegacySceneCollectionName; Builder = { param($d) Build-LegacySceneCollection $d } }
    )) {
        Write-Host ''
        Write-Host "--- $($pair.Label): '$($pair.Name)' ---" -ForegroundColor Cyan
        $json = & $pair.Builder $vstDir
        try {
            $null = $json | ConvertFrom-Json
            Write-Ok 'JSON is valid.'
        } catch {
            Write-Fail "Invalid JSON: $($_.Exception.Message)"
        }
        Write-Host $json
    }
    Write-Host ''
    Write-Ok 'Dry run complete. Nothing was written.'
    exit 0
}

# --- Uninstall --------------------------------------------------------------
if ($Uninstall) {
    if (-not (Is-Admin)) {
        Write-Warn 'Administrator rights are required to edit OBS config.'
        Write-Warn 'Re-launching with elevation...'
        $args = @('-NoProfile','-ExecutionPolicy','Bypass','-File', "`"$PSCommandPath`"", '-Uninstall')
        Start-Process powershell -ArgumentList $args -Verb RunAs -Wait
        exit 0
    }
    $obsDir = Get-ObsConfigDir
    if (Test-Path $obsDir) {
        Stop-Obs
        Backup-ObsConfig $obsDir | Out-Null
        Uninstall-ObsConfig $obsDir
    } else {
        Write-Warn "OBS config not found at: $obsDir"
    }
    exit 0
}

# --- Install ----------------------------------------------------------------
$obsExe = Get-ObsExePath
$needAdmin = $false
if (-not $obsExe) {
    Write-Step 'OBS Studio is not installed.'
    $needAdmin = $true
} else {
    Write-Ok "OBS Studio found: $obsExe"
}

# VST presence checks.
$novaDll   = Find-VstDll 'TDR Nova.dll'
$kotDll    = Find-VstDll 'TDR Kotelnikov.dll'
$slickDll  = Find-VstDll 'TDR VOS SlickEQ.dll'
if (-not $novaDll)  { $needAdmin = $true }
if (-not $kotDll)   { $needAdmin = $true }
if (-not $slickDll) { $needAdmin = $true }

$vbcableInstalled = Test-VBCableInstalled
if (-not $vbcableInstalled) { $needAdmin = $true }

if ($needAdmin -and -not (Is-Admin)) {
    Write-Warn 'Administrator rights are required to install OBS/drivers/plugins.'
    Write-Warn 'Re-launching with elevation...'
    Start-Process powershell -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File', "`"$PSCommandPath`"" -Verb RunAs -Wait
    exit 0
}

# OBS Studio (silent install if needed)
if (-not $obsExe) {
    try {
        $obsExe = Install-Obs
        Write-Ok "OBS Studio installed at: $obsExe"
    } catch {
        Write-Fail "OBS Studio install failed: $($_.Exception.Message)"
        Write-Warn 'Install OBS Studio manually from https://obsproject.com, then re-run this tool.'
        exit 1
    }
}

# --- Fix OBS locale folder (bug in OBS 32.2.1 installer) ----------------
Write-Step 'Checking OBS locale folder...'
$obsStudioRoot = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $obsExe))
$obsStudioLocale = Join-Path $obsStudioRoot 'data\obs-studio\locale'
$obsMainLocale = Join-Path $obsStudioRoot 'data\locale'
Write-Host "  Source: $obsStudioLocale (exists: $(Test-Path -LiteralPath $obsStudioLocale))"
Write-Host "  Dest:   $obsMainLocale (exists: $(Test-Path -LiteralPath $obsMainLocale))"
if ((Test-Path -LiteralPath $obsStudioLocale) -and -not (Test-Path -LiteralPath $obsMainLocale)) {
    Write-Warn 'OBS data/locale folder is missing (installer bug). Creating junction...'
    try {
        New-Item -ItemType Junction -Path $obsMainLocale -Target $obsStudioLocale -Force | Out-Null
        if (Test-Path -LiteralPath $obsMainLocale) {
            Write-Ok "Locale junction created: data\locale -> data\obs-studio\locale"
        } else {
            Write-Warn 'Failed to create locale junction. You may need to re-run as Administrator.'
        }
    } catch {
        Write-Warn "Locale fix failed: $($_.Exception.Message)"
    }
} elseif (Test-Path -LiteralPath $obsMainLocale) {
    Write-Ok 'OBS locale folder present.'
} else {
    Write-Warn "OBS locale folders not found at expected paths."
}

# Ensure OBS has a config dir.
$obsDir = Get-ObsConfigDir
$scenesDir = Join-Path $obsDir 'basic\scenes'
if (-not (Test-Path $obsDir)) {
    Write-Step 'OBS has no config yet - launching it once to create one...'
    Start-Process -FilePath $obsExe -WorkingDirectory (Split-Path $obsExe)
    $deadline = (Get-Date).AddSeconds(30)
    # user.ini is written once OBS has really started, not just created its folder.
    while ((Get-Date) -lt $deadline -and -not (Test-Path (Join-Path $obsDir 'user.ini'))) {
        Start-Sleep -Milliseconds 500
    }
    if (-not (Test-Path $obsDir)) {
        Write-Fail 'OBS did not create its config folder in time.'
        Write-Warn "Expected: $obsDir"
        exit 1
    }
    Stop-Obs
}
Write-Ok "OBS config found: $obsDir"

# Back up the files we are about to overwrite.
$backupDir = Backup-ObsConfig $obsDir

# Close OBS first so it cannot overwrite the new settings.
Stop-Obs

# --- TDR Nova + TDR Kotelnikov + TDR VOS SlickEQ (portable, no installer) --
$vstDir = Resolve-VstInstallPath
Write-Step "VST install directory: $vstDir"
try {
    Install-PortableVst -vstDir $vstDir
    $novaDll  = Find-VstDll 'TDR Nova.dll'
    $kotDll   = Find-VstDll 'TDR Kotelnikov.dll'
    $slickDll = Find-VstDll 'TDR VOS SlickEQ.dll'
    if (-not $novaDll -or -not $kotDll -or -not $slickDll) {
        throw "DLL copy reported OK but OBS cannot find the files at $vstDir."
    }
    Write-Ok "TDR Nova        installed: $novaDll"
    Write-Ok "TDR Kotelnikov  installed: $kotDll"
    Write-Ok "TDR VOS SlickEQ installed: $slickDll"
} catch {
    Write-Fail "VST install failed: $($_.Exception.Message)"
    exit 1
}

# --- Windows audio enhancements (Voice Clarity) off for the microphone -----
# Done before VB-CABLE, which can make itself the default microphone.
Write-Step 'Turning off Windows audio enhancements for the microphone...'
try {
    & (Join-Path $ScriptDir 'Set-MicEnhancements.ps1')
} catch {
    Write-Warn "Could not turn them off: $($_.Exception.Message)"
    Write-Warn 'Do it by hand: Settings > System > Sound > your microphone > Audio enhancements > Off.'
}

# --- VB-Audio Virtual Cable ------------------------------------------------
if (-not $vbcableInstalled) {
    Write-Step 'VB-CABLE is not installed. Installing it now...'
    try {
        Install-VBCable
        Write-Ok 'VB-CABLE installation completed.'
    } catch {
        Write-Fail "VB-CABLE install failed: $($_.Exception.Message)"
        Write-Warn 'You can install it manually from the VBCABLE_Driver_Pack45 folder.'
    }
} else {
    Write-Ok 'VB-CABLE already installed.'
}

# --- Write the OBS settings -------------------------------------------------
# OBS may have been opened again while VB-CABLE was installing.
if (Get-Process obs64, obs32 -ErrorAction SilentlyContinue) { Stop-Obs }
Write-ObsConfig $obsDir $vstDir

# --- VST chunks are natively embedded in scene collection ---
Write-Step 'VST plugin states are verified and will load natively in OBS on startup.'

Write-Host ''
Write-Host 'Done!' -ForegroundColor Green
Write-Host ''
Write-Host 'Installed components:' -ForegroundColor Yellow
Write-Host ('  * OBS Studio:    {0}' -f $obsExe) -ForegroundColor Gray
Write-Host ('  * TDR Nova:        {0}' -f $novaDll)  -ForegroundColor Gray
Write-Host ('  * TDR Kotelnikov:  {0}' -f $kotDll)   -ForegroundColor Gray
Write-Host ('  * TDR VOS SlickEQ: {0}' -f $slickDll) -ForegroundColor Gray
Write-Host '  * VB-Audio Virtual Cable (monitoring device)' -ForegroundColor Gray
Write-Host ''
Write-Host 'Two scene collections were installed (same "Back Office" profile):' -ForegroundColor Yellow
Write-Host ''
Write-Host '  "Back Office"           <- active by default' -ForegroundColor Green
Write-Host 'Mic filter chain (Back Office scene -> Mic/Aux):' -ForegroundColor Yellow
Write-Host '   1. Noise Suppression  (RNNoise)        ENABLED'  -ForegroundColor Gray
Write-Host '   2. Expander           (built-in)       ENABLED  (2:1, -50 dB)'  -ForegroundColor Gray
Write-Host '   3. Noise Gate         (Bangla-tuned)   disabled (toggle in OBS to enable)' -ForegroundColor Gray
Write-Host '   4. TDR Nova                            ENABLED'  -ForegroundColor Gray
Write-Host '   5. TDR Kotelnikov                      ENABLED'  -ForegroundColor Gray
Write-Host '   6. TDR VOS SlickEQ                     ENABLED'  -ForegroundColor Gray
Write-Host '   7. Gain               (built-in)       ENABLED  (+10 dB)' -ForegroundColor Gray
Write-Host '   8. Limiter            (built-in)       ENABLED  (-1 dB)' -ForegroundColor Gray
Write-Host ''
Write-Host '  "Back Office (Old)"     <- switch via Scene Collection menu' -ForegroundColor Green
Write-Host 'Mic filter chain (Back Office (Old) scene -> Mic/Aux):' -ForegroundColor Yellow
Write-Host '   1. Noise Suppression  (RNNoise)        ENABLED'  -ForegroundColor Gray
Write-Host '   2. Noise Gate         (Bangla-tuned)   disabled (toggle in OBS to enable)' -ForegroundColor Gray
Write-Host '   3. Compressor         (OBS built-in)   ENABLED  (ratio 3, thr -20, +3 out)' -ForegroundColor Gray
Write-Host '   4. Limiter            (built-in)       ENABLED  (-3 dB)' -ForegroundColor Gray
Write-Host '   5. TDR VOS SlickEQ                     ENABLED  (original preset state)' -ForegroundColor Gray
Write-Host '   6. Gain               (built-in)       ENABLED  (+6 dB)' -ForegroundColor Gray
Write-Host ''
Write-Host 'In OBS:' -ForegroundColor Yellow
Write-Host '  1. To switch collections: top menu -> Scene Collection -> pick one.' -ForegroundColor Gray
Write-Host '  2. Audio Mixer -> right-click Mic/Aux -> Filters to see the chain for the active collection.' -ForegroundColor Gray
Write-Host '  3. The VST2 .dll files were copied from the project folder; no installer was run.' -ForegroundColor Gray
Write-Host '  4. To pick a different mic, change Mic/Aux in Settings -> Audio.' -ForegroundColor Gray
Write-Host '     Then make it the Windows default mic and run this tool again, so its' -ForegroundColor Gray
Write-Host '     Windows audio enhancements are turned off too.' -ForegroundColor Gray
Write-Host '  5. Monitoring Device (Settings > Audio > Advanced) is set to' -ForegroundColor Gray
Write-Host '     "CABLE Input (VB-Audio Virtual Cable)" for audio monitoring.' -ForegroundColor Gray
Write-Host ''
Write-Host 'For calls (WhatsApp / Discord / Zoom / Teams):' -ForegroundColor Yellow
Write-Host '  -> Set your MICROPHONE to "CABLE Output (VB-Audio Virtual Cable)"' -ForegroundColor White
Write-Host '     so the other person hears your filtered voice.' -ForegroundColor Gray
Write-Host '  -> Set your SPEAKERS/HEADPHONES to your normal playback device' -ForegroundColor White
Write-Host '     so you hear the other person.' -ForegroundColor Gray
Write-Host ''
Write-Host "Backup of previous config: $backupDir" -ForegroundColor DarkGray
Write-Host ''

$vbcableReady = $vbcableInstalled -or (Test-VBCableInstalled)
if ($vbcableReady) {
    Restart-Obs $obsDir $vstDir
} else {
    Write-Warn 'A reboot is required before OBS can use VB-CABLE.'
    Write-Warn 'After rebooting, run this tool again (or open OBS and select the Back Office scene collection).'
}
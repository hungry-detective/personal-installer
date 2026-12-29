#Requires -Version 5.1
<#
  Set-MicEnhancements.ps1
  Turns off Windows "Audio enhancements" (including Voice Clarity) for the
  microphone, so Windows does not cut noise and change the level a second time
  before the OBS filters. Same switch as:
    Settings > System > Sound > (microphone) > Audio enhancements > Off

  .\Set-MicEnhancements.ps1                   turn off for the default microphone
  .\Set-MicEnhancements.ps1 -Name '*USB*'     turn off for microphones by name
  .\Set-MicEnhancements.ps1 -Restore          put back what was there before
  .\Set-MicEnhancements.ps1 -Status           show the current state only

  The previous value is saved once in %ProgramData%\BackOfficeMicFilter, so
  -Restore (also run by Uninstall-All.ps1) only touches what this script changed.
#>
param(
    [string]$Name,
    [switch]$Restore,
    [switch]$Status
)
Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
$StateFile = Join-Path $env:ProgramData 'BackOfficeMicFilter\mic-enhancements.json'

if (-not ('BackOffice.MicFx' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
namespace BackOffice {
    [StructLayout(LayoutKind.Sequential)] public struct PropKey { public Guid Fmt; public int Pid; }
    [StructLayout(LayoutKind.Sequential)] public struct PropVar { public ushort Vt, R1, R2, R3; public IntPtr P1, P2; }

    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IEnum {
        [PreserveSig] int EnumAudioEndpoints(int flow, int mask, out IColl devices);
        [PreserveSig] int GetDefaultAudioEndpoint(int flow, int role, out IDev device);
    }
    [ComImport, Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IColl { [PreserveSig] int GetCount(out int n); [PreserveSig] int Item(int i, out IDev device); }
    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDev {
        [PreserveSig] int Activate(ref Guid iid, int ctx, IntPtr p, out IntPtr o);
        [PreserveSig] int OpenPropertyStore(int mode, out IStore store);
        [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
    }
    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IStore {
        [PreserveSig] int GetCount(out int n); [PreserveSig] int GetAt(int i, out PropKey k);
        [PreserveSig] int GetValue(ref PropKey k, out PropVar v);
    }
    // Undocumented, but it is the interface the Windows Sound settings use.
    [ComImport, Guid("F8679F50-850A-41CF-9C72-430F290290C8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPolicy {
        void N1(); void N2(); void N3(); void N4(); void N5(); void N6(); void N7(); void N8();
        [PreserveSig] int GetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string id, int fxStore, ref PropKey k, out PropVar v);
        [PreserveSig] int SetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string id, int fxStore, ref PropKey k, ref PropVar v);
    }
    public class Mic { public string Id; public string Name; public bool IsDefault; }
    public static class MicFx {
        [DllImport("ole32.dll")] static extern int PropVariantClear(ref PropVar v);
        static object Make(string clsid) { return Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid(clsid))); }
        static IPolicy Policy() { return (IPolicy)Make("870AF99C-171D-4F9E-AF0D-E63DF40C2BC9"); }
        // PKEY_AudioEndpoint_Disable_SysFx
        static PropKey Key() { return new PropKey { Fmt = new Guid("1DA5D803-D492-4EDD-8C23-E0C0FFEE7F0E"), Pid = 5 }; }
        static void Check(int hr) { if (hr < 0) Marshal.ThrowExceptionForHR(hr); }

        public static Mic[] List() {
            var e = (IEnum)Make("BCDE0395-E52F-467C-8E3D-C4579291692E");
            var defaults = new HashSet<string>();
            foreach (int role in new[] { 0, 2 }) {       // normal apps, communications
                IDev d; string id;
                if (e.GetDefaultAudioEndpoint(1, role, out d) == 0 && d.GetId(out id) == 0) defaults.Add(id);
            }
            IColl c; int n; Check(e.EnumAudioEndpoints(1, 1, out c)); Check(c.GetCount(out n));
            var list = new List<Mic>();
            for (int i = 0; i < n; i++) {
                IDev d; string id; IStore s; PropVar v;
                Check(c.Item(i, out d)); Check(d.GetId(out id)); Check(d.OpenPropertyStore(0, out s));
                var k = new PropKey { Fmt = new Guid("A45C254E-DF1C-4EFD-8020-67D146A850E0"), Pid = 14 };
                Check(s.GetValue(ref k, out v));
                string name = v.Vt == 31 ? Marshal.PtrToStringUni(v.P1) : id; PropVariantClear(ref v);
                list.Add(new Mic { Id = id, Name = name, IsDefault = defaults.Contains(id) });
            }
            return list.ToArray();
        }
        // -1 = never set (Windows default: on), 0 = on, 1 = off
        public static int Get(string id) {
            var k = Key(); PropVar v; int hr = Policy().GetPropertyValue(id, 1, ref k, out v);
            if (hr == unchecked((int)0x80070002)) return -1;
            Check(hr); return v.Vt == 19 ? (int)(v.P1.ToInt64() & 0xFFFFFFFF) : -1;
        }
        public static void Set(string id, int value) {
            var k = Key(); var v = new PropVar();
            if (value >= 0) { v.Vt = 19; v.P1 = new IntPtr(value); }
            Check(Policy().SetPropertyValue(id, 1, ref k, ref v));
        }
    }
}
'@
}

function Read-State {
    if (-not (Test-Path -LiteralPath $StateFile)) { return @() }
    return @(Get-Content -LiteralPath $StateFile -Raw -Encoding UTF8 | ConvertFrom-Json | ForEach-Object { $_ })
}
function Save-State([object[]]$items) {
    if (@($items).Count -eq 0) { Remove-Item -LiteralPath $StateFile -Force -ErrorAction SilentlyContinue; return }
    New-Item -ItemType Directory -Path (Split-Path $StateFile) -Force | Out-Null
    ConvertTo-Json -InputObject @($items) | Set-Content -LiteralPath $StateFile -Encoding UTF8
}

if ($Restore) {
    $left = @()
    $saved = @(Read-State)
    if ($saved.Count -eq 0) { Write-Host '  [SKIP] Microphone enhancements were not changed by this tool.' -ForegroundColor DarkGray }
    foreach ($s in $saved) {
        try {
            [BackOffice.MicFx]::Set($s.Id, [int]$s.Previous)
            Write-Host "  [OK] Windows audio enhancements restored: $($s.Name)" -ForegroundColor Green
        } catch {
            # Unplugged microphone: keep the entry so a later run can restore it.
            $left += $s
            Write-Host "  [!] Could not restore '$($s.Name)' (unplugged?): $($_.Exception.Message)" -ForegroundColor Yellow
        }
    }
    Save-State $left
    return
}

# VB-CABLE is not a real microphone, so it is never touched.
$mics = @([BackOffice.MicFx]::List() | Where-Object { $_.Name -notmatch 'VB-Audio|CABLE Output' })
if ($Status) {
    foreach ($m in $mics) {
        $text = if ([BackOffice.MicFx]::Get($m.Id) -eq 1) { 'OFF' } else { 'ON' }
        Write-Host ("  Enhancements {0,-3}  {1}{2}" -f $text, $m.Name, $(if ($m.IsDefault) { '  (default)' }))
    }
    return
}

if ($Name) { $targets = @($mics | Where-Object { $_.Name -like $Name }) }
else {
    $targets = @($mics | Where-Object { $_.IsDefault })
    # VB-CABLE may be the default microphone already; then use the real ones.
    if ($targets.Count -eq 0) { $targets = $mics }
}
if ($targets.Count -eq 0) {
    Write-Host '  [!] No microphone found. Plug it in and run Set-MicEnhancements.ps1.' -ForegroundColor Yellow
    return
}
foreach ($m in $targets) {
    $old = [BackOffice.MicFx]::Get($m.Id)
    if ($old -eq 1) { Write-Host "  [OK] Windows audio enhancements already off: $($m.Name)" -ForegroundColor Green; continue }
    $state = @(Read-State | Where-Object { $_.Id -ne $m.Id }) + [pscustomobject]@{ Id = $m.Id; Name = $m.Name; Previous = $old }
    Save-State $state
    [BackOffice.MicFx]::Set($m.Id, 1)
    if ([BackOffice.MicFx]::Get($m.Id) -ne 1) { throw "Windows did not accept the change for '$($m.Name)'." }
    Write-Host "  [OK] Windows audio enhancements turned off: $($m.Name)" -ForegroundColor Green
}

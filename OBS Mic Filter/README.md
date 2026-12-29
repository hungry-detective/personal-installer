# Back Office Mic Filter - OBS Setup Tool

A complete, automated one-click broadcast audio setup for **OBS Studio** featuring studio-grade **Tokyo Dawn Records (TDR)** VST2 plugins:
* **TDR Nova** (Parallel Dynamic Equalizer & Sibilance Control)
* **TDR Kotelnikov** (Transparent Dynamic Mastering Compressor)
* **TDR VOS SlickEQ** (Musical Analog Tone & Harmonic Saturation)

All plugin settings are natively embedded into the OBS scene collection using exact binary VST2 chunk data—loading instantly, running silently, and persisting permanently across restarts without external automation or background watchers.

---

## 📁 What's Included

```text
OBS_Mic_Filter_Tool\
  Apply-Mic-Filter.bat              (Double-click entry point for 1-click automated setup)
  Apply-Mic-Filter.ps1              (Core installer: OBS, drivers, VSTs, scenes, profile)
  Uninstall-All.bat                 (1-click zero-config uninstaller for clean testing)
  Uninstall-All.ps1                 (Deep cleanup: scenes, profile, VSTs, VB-Cable driver)
  Apply-Installer-ChunkData.ps1     (Syncs configured chunk settings to live scene collections)
  Fix-ChunkData.ps1                 (Emergency repair utility to restore valid chunk data)
  Set-MicEnhancements.ps1           (Turns Windows mic enhancements / Voice Clarity off, or back with -Restore)
  Verify-TDR-Live.ps1               (Live verification script to check plugin runtime values)
  Invoke-OBSRequest.ps1             (OBS WebSocket client helper)
  PLUGIN_SETTINGS.md                (Complete reference of all filter knobs and values)
  MANUAL_PASTE_GUIDE.md             (Raw XML strings & guide to manually paste into plugins)
  README.md                         (This file)
  archive\                          (Timestamped config backups and legacy archives)
  VST-Plugins\
    All TDR x64 Plugins\
      TDR Nova.dll                  (64-bit VST2 dynamic equalizer)
      TDR Kotelnikov.dll            (64-bit VST2 mastering compressor)
      TDR VOS SlickEQ.dll           (64-bit VST2 analog EQ)
  VBCABLE_Driver_Pack45\            (Bundled VB-Audio Virtual Cable driver installer)
```

---

## 🚀 How to Use

### Fresh Install / Setup (1-Click)
1. Copy or extract the `OBS_Mic_Filter_Tool` folder to your PC.
2. Double-click **`Apply-Mic-Filter.bat`**.
3. Accept the Windows UAC (Administrator) prompt.
4. The tool automatically:
   - Installs OBS Studio if missing (via `winget` or high-speed BITS download).
   - Copies the 64-bit TDR VST plugins into `C:\Program Files\Steinberg\VstPlugins\`.
   - Turns off Windows audio enhancements (Voice Clarity) for the default microphone, so noise is not removed twice. The uninstaller puts them back.
   - Installs the VB-Audio Virtual Cable driver and auto-clicks the setup button.
   - Configures OBS Advanced Audio Monitoring to route through **CABLE Input**.
   - Creates the **"Back Office"** profile and scene collection with the complete 8-filter chain pre-configured.
   - Closes OBS and starts it fresh, then checks that the "Back Office" profile and filters really loaded (stop any recording before you run the tool).

### Full Clean Uninstall (1-Click)
If you ever want to test a fresh install from scratch:
1. Double-click **`Uninstall-All.bat`**.
2. It automatically removes the Back Office scenes, profile, VST DLLs, VB-Cable driver, and refreshes Windows Audio services so no ghost devices remain.

---

## 🎛️ Complete 8-Stage Microphone Filter Chain

In OBS under **Audio Mixer** &rarr; right-click **Mic/Aux** &rarr; **Filters**:

| Order | Filter Name | Type | Key Configuration |
|---|---|---|---|
| **1** | **Noise Suppression** | Built-in (RNNoise) | High-quality AI background noise isolation |
| **2** | **Expander** | Built-in | Ratio 2:1, Threshold: -50 dB, Attack: 2 ms, Release: 200 ms, RMS *(lowers room noise and breaths between words)* |
| **3** | **Noise Gate** | Built-in (Speech-tuned) | Open: -44 dB, Close: -48 dB *(disabled by default, easy 1-click toggle)* |
| **4** | **TDR Nova** | VST2 Dynamic EQ | HP 60 Hz (24 dB/oct), LP 30 kHz (24 dB/oct), 4 surgical bands with dynamic control, +5.0 dB output gain |
| **5** | **TDR Kotelnikov** | VST2 Compressor | Threshold: -28.0 dB, Ratio: 3:1, Attack: 1.0 ms, Release: 80/180 ms, Makeup: +7.0 dB, Out Gain: 0 dB |
| **6** | **TDR VOS SlickEQ** | VST2 Analog EQ | German EQ model, Deep saturation (drive 2.0), subtle musical warmth curves |
| **7** | **Gain** | Built-in | +10.0 dB clean volume compensation |
| **8** | **Limiter** | Built-in | Threshold: -1.0 dB safety ceiling (prevents digital clipping/distortion) |

---

## 📋 Documentation & Manual Presets

* **[`PLUGIN_SETTINGS.md`](PLUGIN_SETTINGS.md)**: Full reference table of every knob, frequency, ratio, and setting across the entire audio chain.
* **[`MANUAL_PASTE_GUIDE.md`](MANUAL_PASTE_GUIDE.md)**: Raw XML state strings you can copy and paste directly into TDR Nova, Kotelnikov, and SlickEQ with `Ctrl + V`.

---

## 🔍 Verifying Live Filter Values

To verify that your running OBS instance has loaded all TDR parameters correctly:

1. Open OBS Studio.
2. In PowerShell, run:
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\Verify-TDR-Live.ps1
   ```
3. It will connect to OBS WebSocket and verify that all three live plugins match the reference broadcast state.

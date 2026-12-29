# Complete Reference: Broadcast Microphone Filter Chain Settings

This document contains the exact broadcast settings for the 8-stage microphone filter chain configured in OBS Studio for the **Back Office** setup.

---

## 1. Noise Suppression (Stage 1)
* **Filter Type**: Built-in OBS Filter (`noise_suppress_filter_v2`)
* **Method**: **RNNoise** (High quality AI voice isolation, low CPU usage)
* **Status**: **ENABLED**

---

## 2. Expander (Stage 2)
* **Filter Type**: Built-in OBS Filter (`expander_filter`)
* **Status**: **ENABLED**
* **Preset**: **Expander**
* **Ratio**: **2.00:1**
* **Threshold**: **-50.0 dB**
* **Attack**: **2 ms**
* **Release**: **200 ms**
* **Output Gain**: **0.00 dB**
* **Detection**: **RMS**
* *Gently turns down room noise and breaths between words. Softer than a gate, so word endings stay natural.*

---

## 3. Noise Gate (Stage 3)
* **Filter Type**: Built-in OBS Filter (`noise_gate_filter`)
* **Status**: **Disabled by default** *(easily toggled ON if in an untreated or noisy environment)*
* **Open Threshold**: **-44.0 dB**
* **Close Threshold**: **-48.0 dB**
* **Attack Time**: **2 ms**
* **Hold Time**: **150 ms**
* **Release Time**: **80 ms**

---

## 4. TDR Nova (Stage 4 — Parallel Dynamic Equalizer)
* **Filter Type**: VST2 Plugin (`TDR Nova.dll`)
* **Status**: **ENABLED**

| Band / Section | Frequency | Gain | Q | Filter Type | Dynamics (Dyn) |
|---|---|---|---|---|---|
| **High Pass (HP)** | 60 Hz | — | — | 24 dB/oct | Active (Master HP) |
| **Low Pass (LP)** | 30.0 kHz | — | — | 24 dB/oct | Active (Master LP) |
| **Band 1** (Warmth/Body) | 120 Hz | **+2.5 dB** | 0.50 | High Shelf | On, Thr 0 dB (idle) |
| **Band 2** (Boxiness Clean) | 180 Hz | **-1.0 dB** | 1.00 | Bell | On, Thr 0 dB (idle) |
| **Band 3** (Vocal Presence) | 3000 Hz (3 kHz) | **+1.0 dB** | 1.00 | Bell | **Active Dyn**: Thr -30 dB, Ratio 2.0:1, Attack 10 ms, Release 100 ms |
| **Band 4** (De-Esser / Sibilance) | 8000 Hz (8 kHz) | **-2.0 dB** | 1.60 | High Shelf | **Active Dyn**: Thr -33 dB, Ratio 3.0:1, Attack 1.0 ms, Release 50 ms |
| **Master Gain** | — | **+5.0 dB** | — | — | Clean Output Makeup |
| **EQ Auto Gain** | — | **ON** | — | — | Loudness compensation |
| **Quality** | — | **Precise** | — | — | Studio linear processing |
| **Channels / Sidechain** | — | **Stereo / INT SC** | — | — | Speech-tuned internal detection |

---

## 5. TDR Kotelnikov (Stage 5 — Mastering Compressor)
* **Filter Type**: VST2 Plugin (`TDR Kotelnikov.dll`)
* **Status**: **ENABLED**

| Parameter | Value | Purpose |
|---|---|---|
| **Threshold** | **-28.0 dB** | Catches loud vocal spikes smoothly |
| **Peak Crest** | **3.0** | Balance between peak and RMS detection |
| **Soft Knee** | **1.0** | Transparent, non-abrupt transition into compression |
| **Ratio** | **3 : 1** | Broadcast-standard vocal compression ratio |
| **Attack** | **1.0 ms** | Catches peaks early, so the final limiter has little left to do |
| **Release Peak** | **80 ms** | Rapid recovery for short vocal consonants |
| **Release RMS** | **180 ms** | Smooth body recovery for natural speech cadence |
| **Make Up Gain** | **+7.0 dB** | Restores compressed volume to broadcast level |
| **Out Gain** | **0 dB** | Loudness is set by the Gain filter instead |
| **Sidechain HP (Key HP)** | **80 Hz (3 dB/oct)** | Prevents low-end plosives from triggering compression |
| **Key Stereo Diff** | **80** | Stereo image stabilization |
| **Quality / Mode** | **Precise / Stereo** | Highest-fidelity oversampled compression |

---

## 6. TDR VOS SlickEQ (Stage 6 — Analog Tone & Saturation)
* **Filter Type**: VST2 Plugin (`TDR VOS SlickEQ.dll`)
* **Status**: **ENABLED**

| Parameter | Value | Purpose |
|---|---|---|
| **Low Band** | **+2.5 dB @ 90 Hz (Shelf)** | Sub-vocal richness and warmth |
| **Mid Band** | **0 dB @ 1000 Hz (Bell)** | Flat, keeps the voice natural |
| **High Band** | **+3.0 dB @ 9500 Hz (Shelf)** | Smooth, airy broadcast sheen without harshness |
| **High Pass Filter (HPF)** | **30 Hz (On)** | Subsonic rumble protection |
| **EQ Model** | **German** | Characteristic musical curve with silky top end |
| **EQ Saturation** | **ON** | Subtle analog harmonic warmth |
| **Output Saturation** | **Model: Deep, Drive: 2.0** | Light warmth without audible distortion |
| **Quality** | **Full** | Pristine oversampling |
| **Auto Gain** | **ON** | Prevents output clipping across EQ boosts |

---

## 7. Gain (Stage 7)
* **Filter Type**: Built-in OBS Filter (`gain_filter`)
* **Gain**: **+10.0 dB**
* **Purpose**: Clean volume compensation ensuring dialogue consistently sits between -12 dB and -6 dB (OBS yellow/green target zone).

---

## 8. Limiter (Stage 8)
* **Filter Type**: Built-in OBS Filter (`limiter_filter`)
* **Threshold**: **-1.0 dB**
* **Release**: **60 ms**
* **Purpose**: Absolute digital ceiling. Completely prevents clipping, distortion, and microphone red-lining regardless of shouting or loud laughter.

---

## Automatic vs Manual Application

* **Automatic (Default)**: Running [`Apply-Mic-Filter.bat`](Apply-Mic-Filter.bat) embeds these exact binary chunk states directly into your OBS scene collection without any manual knob turning.
* **Manual Paste**: If you want to copy and paste these states directly into the plugin UIs by hand, see the step-by-step instructions and raw XML in [`MANUAL_PASTE_GUIDE.md`](MANUAL_PASTE_GUIDE.md).

# How to Manually Copy & Paste TDR Plugin States in OBS Studio

Tokyo Dawn Records (TDR) plugins have a built-in clipboard feature that allows you to copy and paste entire plugin presets directly into the interface with a single **`Ctrl + V`**.

If you ever want to manually import or verify your plugin settings without running scripts, follow this guide.

---

## Quick Step-by-Step Instructions

1. Open **OBS Studio**.
2. In the **Audio Mixer** panel, find **Mic/Aux** &rarr; click the three dots (`⋮`) or right-click &rarr; select **Filters**.
3. Select the plugin you want to configure (e.g. **TDR Nova**, **TDR Kotelnikov**, or **TDR VOS SlickEQ**).
4. Click the **"Open Plugin Interface"** button to open the plugin's graphical window.
5. Copy the corresponding XML code snippet below (from `<TDR...` to `.../>`).
6. Click anywhere inside the TDR plugin window so it has focus, then press **`Ctrl + V`** on your keyboard.
   *(Alternatively: Right-click an empty area of the plugin background or click the preset menu and choose **"Paste state (Ctrl+V)"**).*
7. The knobs, EQ bands, and dynamic curves will instantly snap to the exact broadcast values!

---

## 1️⃣ TDR Nova — EQ & Dynamic Voice Processing

### For TDR Nova Free Edition (Bundled in this tool)
```xml
<TDRNova bandSelected_1="Off" bandActive_1="On" bandGain_1="1.5" bandQ_1="0.80" bandFreq_1="120" bandType_1="Bell" bandSCQ_1="0.80" bandSCFreq_1="120" bandSCType_1="Linked" bandDynActive_1="Off" bandDynThreshold_1="0.0" bandDynRatio_1="2.0" bandDynSplit_1="Off" bandDynAttack_1="0.18" bandDynReleaseType_1="Dynamic" bandDynRelease_1="23" bandSelected_2="Off" bandActive_2="On" bandGain_2="-1.5" bandQ_2="1.00" bandFreq_2="180" bandType_2="Bell" bandSCQ_2="1.00" bandSCFreq_2="180" bandSCType_2="Linked" bandDynActive_2="Off" bandDynThreshold_2="0.0" bandDynRatio_2="2.0" bandDynSplit_2="Off" bandDynAttack_2="0.18" bandDynReleaseType_2="Dynamic" bandDynRelease_2="23" bandSelected_3="Off" bandActive_3="On" bandGain_3="1.8" bandQ_3="1.00" bandFreq_3="3000" bandType_3="Bell" bandSCQ_3="1.00" bandSCFreq_3="3000" bandSCType_3="Linked" bandDynActive_3="On" bandDynThreshold_3="-30.0" bandDynRatio_3="2.0" bandDynSplit_3="On" bandDynAttack_3="10.0" bandDynReleaseType_3="Dynamic" bandDynRelease_3="100" bandSelected_4="Off" bandActive_4="On" bandGain_4="-2.5" bandQ_4="1.60" bandFreq_4="7500" bandType_4="High S" bandSCQ_4="1.60" bandSCFreq_4="7500" bandSCType_4="Linked" bandDynActive_4="On" bandDynThreshold_4="-33.0" bandDynRatio_4="3.0" bandDynSplit_4="On" bandDynAttack_4="1.0" bandDynReleaseType_4="Dynamic" bandDynRelease_4="50" hpSelected_master="Off" hpActive_master="On" hpFreq_master="60" hpType_master="24dB/oct" lpSelected_master="Off" lpActive_master="On" lpFreq_master="30000" lpType_master="24dB/oct" bandGain_wide="0.0" bandDynActive_wide="Off" bandDynThreshold_wide="-35.0" bandDynRatio_wide="2.0" bandDynAttack_wide="10.0" bandDynReleaseType_wide="Dynamic" bandDynRelease_wide="100" bypass_master="Off" delta_master="Off" dryMix_master="100.0" gain_master="5.0" eqAutoGainParam="On" qualityParam="Precise" channelsParam="Mono" analyzerModeParam="Analyzer: Out" sidechainModeParam="INT SC"/>
```

### For TDR Nova Gentleman's Edition (GE / Paid version)
```xml
<TDRNovaGE bandSelected_1="Off" bandActive_1="On" bandGain_1="1.5" bandQ_1="0.80" bandFreq_1="120" bandType_1="Bell" bandSCQ_1="0.80" bandSCFreq_1="120" bandSCType_1="Linked" bandDynActive_1="Off" bandDynThreshold_1="0.0" bandDynRatio_1="2.0" bandDynSplit_1="Off" bandDynAttack_1="0.18" bandDynReleaseType_1="Dynamic" bandDynRelease_1="23" bandSelected_2="Off" bandActive_2="On" bandGain_2="-1.5" bandQ_2="1.00" bandFreq_2="180" bandType_2="Bell" bandSCQ_2="1.00" bandSCFreq_2="180" bandSCType_2="Linked" bandDynActive_2="Off" bandDynThreshold_2="0.0" bandDynRatio_2="2.0" bandDynSplit_2="Off" bandDynAttack_2="0.18" bandDynReleaseType_2="Dynamic" bandDynRelease_2="23" bandSelected_3="Off" bandActive_3="On" bandGain_3="1.8" bandQ_3="1.00" bandFreq_3="3000" bandType_3="Bell" bandSCQ_3="1.00" bandSCFreq_3="3000" bandSCType_3="Linked" bandDynActive_3="On" bandDynThreshold_3="-30.0" bandDynRatio_3="2.0" bandDynSplit_3="On" bandDynAttack_3="10.0" bandDynReleaseType_3="Dynamic" bandDynRelease_3="100" bandSelected_4="Off" bandActive_4="On" bandGain_4="-2.5" bandQ_4="1.60" bandFreq_4="7500" bandType_4="High S" bandSCQ_4="1.60" bandSCFreq_4="7500" bandSCType_4="Linked" bandDynActive_4="On" bandDynThreshold_4="-33.0" bandDynRatio_4="3.0" bandDynSplit_4="On" bandDynAttack_4="1.0" bandDynReleaseType_4="Dynamic" bandDynRelease_4="50" bandSelected_5="Off" bandActive_5="Off" bandGain_5="0.0" bandQ_5="1.00" bandFreq_5="3500" bandType_5="Bell" bandSCQ_5="1.00" bandSCFreq_5="3500" bandSCType_5="Linked" bandDynActive_5="Off" bandDynThreshold_5="0.0" bandDynRatio_5="2.0" bandDynSplit_5="Off" bandDynAttack_5="0.18" bandDynReleaseType_5="Dynamic" bandDynRelease_5="23" bandSelected_6="Off" bandActive_6="Off" bandGain_6="0.0" bandQ_6="0.71" bandFreq_6="10000" bandType_6="High S" bandSCQ_6="0.71" bandSCFreq_6="10000" bandSCType_6="Linked" bandDynActive_6="Off" bandDynThreshold_6="0.0" bandDynRatio_6="2.0" bandDynSplit_6="Off" bandDynAttack_6="0.18" bandDynReleaseType_6="Dynamic" bandDynRelease_6="23" hpSelected_master="Off" hpActive_master="On" hpFreq_master="60" hpType_master="24dB/oct" lpSelected_master="Off" lpActive_master="On" lpFreq_master="30000" lpType_master="24dB/oct" bandGain_wide="0.0" bandDynActive_wide="Off" bandDynThreshold_wide="-35.0" bandDynRatio_wide="2.0" bandDynAttack_wide="10.0" bandDynReleaseType_wide="Dynamic" bandDynRelease_wide="100" bypass_master="Off" delta_master="Off" dryMix_master="100.0" gain_master="5.0" eqAutoGainParam="On" qualityParam="Precise" channelsParam="Mono" analyzerModeParam="Analyzer: Out" sidechainModeParam="INT SC"/>
```

---

## 2️⃣ TDR Kotelnikov — Transparent Mastering Compressor

```xml
<TDRKotelnikov thresholdParam="-24.0" peakCrestParam="3.0" softKneeParam="1.5" ratioParam="2.5" attackParam="5.0" releasePeakParam="80" releaseRMSParam="180" makeUpParam="6.5" dryMixParam="off" dryWetParam="100.0" dryMixModeParam="Dry Mix" outGainParam="3.5" keyHPFrequencyParam="80" keyHPSlopeParam="3dB/oct" keyStereoDiffParam="80" deltaParam="Off" bypassParam="Off" qualityParam="Precise" modeParam="Stereo" grDispScaleParam="0" grDispModeParam="Gain Reduction"/>
```

---

## 3️⃣ TDR VOS SlickEQ — Analog Tone & Saturation

```xml
<TDRVOSSlickEQ lowBandGainParam="2.0" lowBandFreqParam="90" lowBandShapeParam="Shelf" midBandGainParam="1.6" midBandFreqParam="1000" highBandGainParam="2.0" highBandFreqParam="9500" highBandShapeParam="Shelf" eqModelParam="German" eqSatParam="On" hpFreqParam="30" outSatModelParam="Deep" outSatDriveParam="12.0" outGainParam="0.0" bypassParam="Off" modeParam="Stereo" lowBandBypassParam="Off" midBandBypassParam="Off" highBandBypassParam="Off" autoGainParam="On" qualityParam="Full"/>
```

---

## 💡 Important Tips
* **Free vs Paid Edition tag**: The free edition of TDR Nova ignores XML that begins with `<TDRNovaGE>`. If you are using the free edition included in this folder, make sure the tag starts with `<TDRNova>` (as provided in the first code box above).
* **Copying**: Make sure you copy the entire line including the opening `<` and closing `/>`.
* **Automatic Backup**: If you prefer one-click setup instead of manual pasting, you can simply run [`Apply-Mic-Filter.bat`](Apply-Mic-Filter.bat), which embeds these settings directly into OBS automatically.

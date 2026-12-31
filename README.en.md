<p align="center">
  <img src="assets/AppIcon-squircle.png" width="128" height="128" alt="NullShot Icon" />
</p>

<h1 align="center">NullShot</h1>

<p align="center">
  <strong>Instant capture. Zero trace.</strong><br/>
  A lightweight, native Rust + GPU (<code>wgpu</code>) screenshot, scrolling capture, hardware screen recorder, offline OCR, <strong>Anti-AI irreversible redaction</strong>, and dual-layer watermark tool for macOS (with a cross-platform architecture ready for Windows).
</p>

<p align="center">
  <a href="README.md">简体中文</a> · <strong>English</strong>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue.svg" alt="License: GPL-3.0" /></a>
  <img src="https://img.shields.io/badge/Platform-macOS%2014%2B-black.svg" alt="macOS 14+" />
  <img src="https://img.shields.io/badge/Built%20with-Rust%20%2B%20Metal-orange.svg" alt="Rust + Metal" />
</p>

---

## Visual Showcase

### Anti-AI Zero-Information Redaction (`core-redact`)
Unlike reversible Gaussian blur or standard mosaic (which modern diffusion & super-resolution AI models can reconstruct), NullShot **destroys original pixels before export** so mutual information between input and output is strictly zero (`I(X; Y) = 0`), and strips all EXIF/XMP/tEXt metadata.

![NullShot Anti-AI Redaction Comparison](docs/images/anti-ai-redaction.png)

### Beautifier Frame, Highlighter & Dual-Layer Anti-AI Watermark (`core-watermark`)
Add macOS-style gradient frames, multiply highlighter strokes, step tags, adaptive anti-AI tiled watermarks, PNG logos, or bottom EXIF bars—while optionally embedding an invisible keyed 2D-DCT blind watermark that survives WeChat/JPEG compression and arbitrary crops.

![NullShot Beautifier & Anti-AI Watermark](docs/images/beautify-and-watermark.png)

---

## Key Features

- **Anti-AI Irreversible Redaction (`core-redact`)**
  - `FakeMosaic` (CSPRNG random blocks with zero mutual information), `SmartErase` (exterior-only background fill), `FrostedNoise`, `SemanticMask`, and `SolidBlock`
  - Optional length jitter (defeats character-count inference) & OCR text-line boundary snapping
  - One-click offline sensitive data scanner (API keys, JWTs, emails, phone numbers, IPs)
  - Clean re-encoded PNG / JPEG export with zero metadata leakage
- **Dual-Layer Watermark & Forensic Tracing (`core-watermark`)**
  - Visible styles: Anti-AI Tiled (adaptive contrast + micro-jitter), PNG Image (single / tiled), Corner Stamp, Footer EXIF Bar, Region Stamp
  - Invisible keyed 2D-DCT blind watermark + built-in drag-and-drop forensic decoder
  - Real-time 60fps watermark burn-in for both MP4 and GIF recordings
- **Pro Capture, Editing, Beautifier & Pinning**
  - Instant live transparent selector with multi-display cursor detection, window & UI-element snapping
  - 11×11 pixel magnifier loupe & eyedropper (`C` copies `HEX`/`RGB`, `R` toggles format)
  - Delayed capture (`3s` / `5s`) with native non-activating countdown overlay
  - Editable annotations (Rect, Ellipse, Line, Arrow, Brush, Multiply Highlighter, Text, Step Tags) with click-to-select, move, corner resize, and delete
  - Persistent Capture History gallery with **native macOS file drag-out** directly into Slack, WeChat, Lark, Browser, or Finder
  - Floating Pin to Screen windows: clipboard instant pin (`⌘⇧P`), toggle hide/show all pins (`⌘⇧H`), in-pin quick draw/redaction, save, opacity & click-through lock
- **Hardware Screen Recording & Scrolling Capture**
  - macOS `ScreenCaptureKit` + `VideoToolbox` H.264 MP4 & hardware-timed parallel-quantized 15fps GIF
  - Pre-record setup card: system audio, selectable microphone, resizable draggable circular webcam PiP (MP4 & GIF), cursor, click rings, live Keystroke HUD burn-in, and `3s` / `5s` countdown
  - Native non-activating `NSPanel` recording bar & click-through viewfinder frame + post-record lossless MP4 Trim (`AVAssetExportSession`)
  - Native `NSPanel` scrolling capture (`core-stitch`) with automatic sticky header/footer removal
- **Offline Apple Vision OCR & Native macOS Experience**
  - Zero bundled model bloat; pre-warmed Apple Neural Engine OCR & barcode/QR detection
  - Dynamic `NSApplicationActivationPolicy` (`Accessory` mode when hidden—no zombie Dock / `⌘+Tab` icon), Launch at Login, Start Minimized, customizable global hotkeys, bilingual ZH/EN UI, and GitHub Releases update checker

---

## Install & Build (macOS 14+)

### Download Prebuilt DMG
Grab the latest macOS `.dmg` from **[GitHub Releases](https://github.com/RootFlowAI/NullShot/releases)**, open it, and drag **NullShot.app** into **Applications**.

### Build from Source

```bash
# Run core engine unit tests
cargo test -p core-redact -p core-watermark -p core-stitch -p core-engine

# Build, bundle, and sign dist/NullShot.app (auto-generates AppIcon.icns)
bash scripts/bundle-macos.sh

# Package drag-to-Applications DMG installer
bash scripts/package-dmg.sh
```

For Developer ID signing, Apple Notarization (`notarytool`), and GitHub Actions automated releases, see **[docs/signing-and-notarization.md](docs/signing-and-notarization.md)**.
For technical architecture details, see **[docs/technical-design.md](docs/technical-design.md)**.

---

## License

NullShot is licensed under the **[GNU General Public License v3.0 (GPL-3.0)](LICENSE)**.

- You are free to use, study, and modify the source code.
- Any distributed derivative work must also be open-sourced under GPL-3.0.
- For commercial closed-source licensing or enterprise inquiries, please contact **RootFlowAI**.

<p align="center">
  <img src="assets/AppIcon-squircle.png" width="128" height="128" alt="NullShot Icon" />
</p>

<h1 align="center">NullShot</h1>

<p align="center">
  <strong>Instant capture. Zero trace.</strong><br/>
  基于 Rust + GPU (<code>wgpu</code>) 的极速轻量跨平台（macOS 优先，架构兼容 Windows）截图、滚动长图、硬件录屏、离线 OCR、防 AI 不可逆打码与明暗双水印工具。
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue.svg" alt="License: GPL-3.0" /></a>
  <img src="https://img.shields.io/badge/Platform-macOS%2014%2B-black.svg" alt="macOS 14+" />
  <img src="https://img.shields.io/badge/Built%20with-Rust%20%2B%20Metal-orange.svg" alt="Rust + Metal" />
</p>

---

## 核心特性

### 1. 防 AI 不可逆打码引擎 (`core-redact`)
传统高斯模糊与像素化在现代扩散模型 / 超分重建下容易被逆向还原。NullShot 在像素导出前**彻底销毁原像素信息（互信息严格为 0）**：
- **伪马赛克 (`FakeMosaic`)**：CSPRNG 加密随机色块生成，完全不读取选区内部像素
- **无痕擦除 (`SmartErase`)**：仅采样外围背景边缘色进行自然过渡重构
- **伪磨砂噪点 (`FrostedNoise`)** / **语义斜纹 (`SemanticMask`)** / **纯色硬遮盖 (`SolidBlock`)**
- **防字数推断长度扰动 + OCR 文本边界防漏字对齐**：杜绝上下笔画残留与长度侧信道推断
- **一键极速敏感信息扫描**：本地离线自动识别 API Key、JWT、手机号、邮箱、IP、密钥字段并自动打码
- **导出级元数据净化**：全新编码流导出无 EXIF / XMP / tEXt 泄漏的纯净 PNG / JPEG（杜绝 aCropalypse 类尾部数据残留）

### 2. 抗 AI 明暗双水印与隐形溯源 (`core-watermark`)
- **可见明水印**：支持抗 AI 平铺（自适应局部反色 + 随机微扰动破除 AI 周期去水印先验）、自定义透明 PNG 图片平铺/印章、角标、底部 EXIF 签名栏、区域盖印，内置 6 套一键预设
- **隐形 2D-DCT 暗水印**：肉眼无感（PSNR > 42 dB），带专属密钥与 CRC-16 校验，抗微信/JPEG 压缩、亮度偏移与任意非对齐裁剪
- **内置法证验真解码器**：将任意 PNG / JPG 拖入主窗口即可毫秒级溯源解码
- **录屏 60fps 实时烧录水印**：MP4 与 GIF 录屏均支持实时叠加防泄密水印

### 3. 极速截图、标注、美化与贴图
- **零预抓屏透明选区**：唤起即选，自动识别多显示器光标所在屏、窗口与 UI 控件吸附
- **11×11 像素级放大镜 & 取色器**：实时显示坐标与 `HEX / RGB` 色值，按 `C` 一键复制、`R` 切换格式
- **延时截图（3s / 5s）**：原生非激活倒计时浮窗，轻松截取右键菜单与悬停提示
- **完整可二次编辑标注**：矩形、椭圆、直线、箭头、画笔、正片叠底**荧光笔**、文字、序号标签；支持点击选中、拖拽移动、四角缩放与 `Backspace` 单独删除
- **一键美化外壳**：6 套渐变/极简背景 + 留白、圆角、柔和阴影实时调节（完整保留隐形暗水印）
- **贴图置顶（Pin to Screen）**：支持**剪贴板一键贴图**（默认 `⌘⇧P`）、滚轮缩放、透明度切换、**在贴图上直接画笔/打码**、保存及鼠标穿透模式
- **持久化捕获历史画廊**：本地自动留存缩略图与索引，支持一键重复制、二次打开编辑、贴图与访达定位

### 4. 硬件加速录屏与滚动长截图
- **macOS `ScreenCaptureKit` + `VideoToolbox` 硬件直写 MP4** 与 **15fps 硬件定时并行量化 GIF**
- **录前准备面板**：自由配置系统音频（扬声器）、具体麦克风设备、圆形可拖拽/滚轮缩放摄像头画中画（MP4 & GIF 均支持）、鼠标指针、点击光圈、**实时按键提示（Keystroke HUD）** 与 **3s / 5s 录前倒计时**
- **原生非激活 `NSPanel` 录制控制条 + 穿透红框**：点击任意应用或全屏视频永不消失、不可误拉变形；录制完成弹出快捷卡片，支持一键复制文件、另存为及 **MP4 原生无损掐头去尾裁剪（Trim）**
- **滚动长截图 (`core-stitch`)**：原生非激活绿框与悬浮控制条，自动识别并剔除固定顶栏/底栏，支持自动滚屏与手动滚动实时拼接

### 5. 零体积离线 OCR & 原生 macOS 体验
- **Apple Vision ANE 神经引擎预热 + 投机式后台 OCR**：零内置模型体积，毫秒级中英混排与二维码识别
- **动态程序坞策略**：关闭主窗口收起到菜单栏时自动切换为 `Accessory` 模式，不占程序坞与 `⌘+Tab`；支持开机自启动、静默启动、完全自定义全局快捷键与单实例防重开

---

## 本地构建与运行（macOS 14+）

### 环境要求
- macOS 14.0+（Apple Silicon / Intel）
- Rust 工具链（`rustup`）与 Xcode Command Line Tools

### 测试与打包

```bash
# 运行核心引擎全部单元测试（防 AI 零互信息、暗水印抗裁剪/压缩、滚动拼接、元数据净化）
cargo test -p core-redact -p core-watermark -p core-stitch -p core-engine

# 编译 Release 并打包签名 dist/NullShot.app（含自动生成 AppIcon.icns）
bash scripts/bundle-macos.sh

# 启动应用
open dist/NullShot.app
```

> **提示**：`scripts/bundle-macos.sh` 会自动检测本地钥匙串中的 `Apple Development` / `Developer ID Application` 证书进行持久化签名（避免每次重新编译后 macOS TCC 屏幕录制权限失效）；也可通过 `NULLSHOT_SIGN_ID="..." bash scripts/bundle-macos.sh` 指定签名身份。

---

## 架构概览

```text
crates/
├── platform-api/       # 跨平台抽象 Trait（捕屏、OCR、录屏、原生悬浮层、系统权限）
├── platform-macos/     # macOS 原生桥接（ScreenCaptureKit / VideoToolbox / Apple Vision / AppKit NSPanel）
├── platform-windows/   # Windows 后端占位（Phase 3：WGC / WinRT OCR / Media Foundation）
├── core-redact/        # 防 AI 不可逆打码引擎与敏感信息正则检测
├── core-watermark/     # 抗 AI 明水印与 2D-DCT 隐形暗水印编解码
├── core-stitch/        # 滚动长图特征对齐与固定栏剔除拼接引擎
├── core-engine/        # 矢量光栅化、美化外壳、无元数据纯净导出与并行 GIF 量化
└── nullshot-app/       # egui + wgpu (Metal) 原生桌面端、历史画廊、贴图与全局快捷键
```

详细技术设计方案见 [docs/technical-design.md](docs/technical-design.md)。

---

## 开源协议

本项目采用 **[GNU General Public License v3.0 (GPL-3.0)](LICENSE)** 开源协议发布。

- 你可以自由使用、研究和修改本项目源码；
- 若基于本项目进行二次开发并对外分发，必须同样以 GPL-3.0 协议开源全部衍生代码；
- 如需用于闭源商业产品或企业定制授权，请联系 **RootFlowAI** 获取商业双授权。

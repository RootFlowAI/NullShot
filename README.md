<p align="center">
  <img src="assets/AppIcon-squircle.png" width="128" height="128" alt="NullShot Icon" />
</p>

<h1 align="center">NullShot</h1>

<p align="center">
  <strong>Instant capture. Zero trace.</strong><br/>
  基于 Rust + GPU (<code>wgpu</code>) 的极速轻量跨平台（macOS 优先，架构兼容 Windows）截图、滚动长图、硬件录屏、离线 OCR、<strong>防 AI 不可逆打码</strong>与明暗双水印工具。
</p>

<p align="center">
  <strong>简体中文</strong> · <a href="README.en.md">English</a>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue.svg" alt="License: GPL-3.0" /></a>
  <img src="https://img.shields.io/badge/Platform-macOS%2014%2B-black.svg" alt="macOS 14+" />
  <img src="https://img.shields.io/badge/Built%20with-Rust%20%2B%20Metal-orange.svg" alt="Rust + Metal" />
</p>

---

## 实机效果展示

### 防 AI 不可逆打码（`core-redact`）
传统高斯模糊与像素化在现代扩散模型 / 超分重建下容易被逆向还原。NullShot 在导出前**彻底销毁选区原像素（互信息严格为 0）**，同时剥离全部 EXIF / XMP / tEXt 图片元数据：

![NullShot 防 AI 不可逆打码效果对比](docs/images/anti-ai-redaction.png)

### 一键美化外壳、荧光笔标注与抗 AI 明暗双水印（`core-watermark`）
内置多款渐变/极简美化外壳、正片叠底荧光笔、序号标注、自适应反色抗 AI 平铺水印、透明 PNG 印章及底部 EXIF 签名栏，并支持静默嵌入抗压缩/抗裁剪的 2D-DCT 隐形溯源暗水印：

![NullShot 美化外壳与抗 AI 水印效果](docs/images/beautify-and-watermark.png)

---

## 核心特性

### 1. 防 AI 不可逆打码引擎 (`core-redact`)
- **伪马赛克 (`FakeMosaic`)**：CSPRNG 加密随机色块生成，完全不读取选区内部像素
- **无痕擦除 (`SmartErase`)**：仅采样外围背景边缘色进行自然过渡重构
- **伪磨砂噪点 (`FrostedNoise`)** / **语义斜纹 (`SemanticMask`)** / **纯色硬遮盖 (`SolidBlock`)**
- **防字数推断长度扰动 + OCR 文本边界防漏字对齐**
- **一键极速敏感信息扫描**：本地离线自动识别 API Key、JWT、手机号、邮箱、IP、密钥字段并自动打码
- **导出级元数据净化**：全新编码流导出无元数据泄漏的纯净 PNG / JPEG（支持压缩质量与自定义文件命名模板）

### 2. 抗 AI 明暗双水印与隐形溯源 (`core-watermark`)
- **可见明水印**：抗 AI 平铺（自适应局部反色 + 随机微扰动）、自定义透明 PNG 图片平铺/印章、角标、底部 EXIF 签名栏、区域盖印，内置 6 套一键预设
- **隐形 2D-DCT 暗水印**：肉眼不可见，带专属密钥校验，抗微信/JPEG 压缩、亮度偏移与任意非对齐裁剪
- **内置验真解码器**：将任意 PNG / JPG 拖入主窗口即可一键溯源
- **录屏 60fps 实时烧录水印**：MP4 与 GIF 录屏均支持实时叠加防泄密水印

### 3. 极速截图、标注、美化与贴图
- **零预抓屏透明选区**：唤起即选，自动识别多显示器光标所在屏、窗口与 UI 控件吸附
- **11×11 像素级放大镜 & 取色器**：实时显示坐标与 `HEX / RGB` 色值，按 `C` 一键复制、`R` 切换格式
- **延时截图（3s / 5s）**：原生非激活倒计时浮窗，轻松截取右键菜单与悬停提示
- **完整可二次编辑标注**：矩形、椭圆、直线、箭头、画笔、正片叠底**荧光笔**、文字、序号标签；支持点击选中、拖拽移动、四角缩放与 `Backspace` 单独删除
- **一键美化外壳**：6 套渐变/极简背景 + 留白、圆角、柔和阴影实时调节（完整保留隐形暗水印）
- **贴图置顶（Pin to Screen）**：支持**剪贴板一键贴图**（`⌘⇧P`）、**一键隐藏/恢复全部贴图**（`⌘⇧H`）、滚轮缩放、透明度切换、**贴图内直接画笔/打码**、保存与鼠标穿透模式
- **持久化捕获历史画廊**：本地留存缩略图与索引，支持一键重复制、二次打开编辑、贴图、访达定位，以及**直接拖拽缩略图发送至微信 / 飞书 / 浏览器 / 访达**

### 4. 硬件加速录屏与滚动长截图
- **macOS `ScreenCaptureKit` + `VideoToolbox` 硬件直写 MP4** 与 **15fps 硬件定时并行量化 GIF**
- **录前准备面板**：自由配置系统音频（扬声器）、具体麦克风设备、圆形可拖拽/滚轮缩放摄像头画中画（MP4 & GIF 均支持）、鼠标指针、点击光圈、**实时按键提示（Keystroke HUD）** 与 **3s / 5s 录前倒计时**
- **原生非激活 `NSPanel` 录制控制条 + 穿透红框**：点击任意应用或全屏视频永不消失；录完弹出快捷卡片，支持复制、另存为与 **MP4 原生无损掐头去尾裁剪（Trim）**
- **滚动长截图 (`core-stitch`)**：原生非激活绿框与悬浮控制条，自动识别并剔除固定顶栏/底栏，支持自动滚屏与手动滚动实时拼接

### 5. 零体积离线 OCR & 原生 macOS 体验
- **Apple Vision ANE 神经引擎预热 + 投机式后台 OCR**：零内置模型体积，离线中英混排与二维码识别
- **完整 macOS 原生体验**：收起到菜单栏自动切换 `Accessory` 策略（不占程序坞与 `⌘+Tab`）、开机自启动、静默启动、完全自定义全局快捷键、单实例防重开、中/英文界面即时切换、应用内检查 GitHub Releases 更新

---

## 下载与本地构建（macOS 14+）

### 直接下载安装包
前往 **[GitHub Releases](https://github.com/RootFlowAI/NullShot/releases)** 下载最新 `.dmg`，打开后将 **NullShot.app** 拖入 **Applications** 即可使用。

### 从源码编译与打包 DMG

```bash
# 运行核心引擎单元测试
cargo test -p core-redact -p core-watermark -p core-stitch -p core-engine

# 编译 Release 并签名 dist/NullShot.app（自动生成 AppIcon.icns）
bash scripts/bundle-macos.sh

# 打包带拖拽安装界面的 macOS DMG 安装包
bash scripts/package-dmg.sh
```

> **Developer ID 签名与 Apple 公证（Notarization）**：完整本地脚本与 GitHub Actions 自动公证发版配置见 **[docs/signing-and-notarization.md](docs/signing-and-notarization.md)**。

---

## 架构概览

```text
crates/
├── platform-api/       # 跨平台抽象 Trait（捕屏、OCR、录屏、原生悬浮层、文件拖出、系统权限）
├── platform-macos/     # macOS 原生桥接（ScreenCaptureKit / VideoToolbox / Apple Vision / AppKit NSPanel）
├── platform-windows/   # Windows 后端占位（Phase 3：WGC / WinRT OCR / Media Foundation）
├── core-redact/        # 防 AI 不可逆打码引擎与敏感信息正则检测
├── core-watermark/     # 抗 AI 明水印与 2D-DCT 隐形暗水印编解码
├── core-stitch/        # 滚动长图特征对齐与固定栏剔除拼接引擎
├── core-engine/        # 矢量光栅化、美化外壳、无元数据纯净导出与并行 GIF 量化
└── nullshot-app/       # egui + wgpu (Metal) 原生桌面端、历史画廊、双语国际化与更新检查
```

详细技术设计方案见 [docs/technical-design.md](docs/technical-design.md)。

---

## 开源协议

本项目采用 **[GNU General Public License v3.0 (GPL-3.0)](LICENSE)** 开源协议发布。

- 你可以自由使用、研究和修改本项目源码；
- 若基于本项目进行二次开发并对外分发，必须同样以 GPL-3.0 协议开源全部衍生代码；
- 如需用于闭源商业产品或企业定制授权，请联系 **RootFlowAI** 获取商业双授权。

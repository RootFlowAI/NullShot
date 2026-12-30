# NullShot 技术架构与实施设计方案

> **Instant capture. Zero trace.** — 基于 Rust + GPU 渲染的极速轻量跨平台（macOS + Windows）截图、滚动长图、硬件录屏、离线 OCR 与不可逆防 AI 打码工具。

---

## 1. 产品目标与核心约束

| 维度 | 目标指标 | 实现手段 |
| :--- | :--- | :--- |
| **轻量低占用** | 常驻空载内存 `< 25 MB`，CPU `0%`，安装包 `< 15 MB` | 无 WebView/Electron，常驻仅留菜单栏托盘与热键监听；画布/纹理/录屏管线按需创建、用完即毁 |
| **极致速度** | 快捷键唤起 `< 50 ms`，4K/5K 屏标注打码 `120 fps` | `wgpu`（macOS Metal / Windows DX12）硬件渲染管线 + 零拷贝屏幕捕获 |
| **防 AI 不可逆打码** | 选区最终像素与原像素**互信息严格等于 0** | 彻底销毁原始像素：智能背景无痕擦除、CSPRNG 零信息伪马赛克、语义占位替换 + 长度扰动、OCR 边界安全外扩、敏感信息自动检测、导出级元数据/冗余块剥离 |
| **双端跨平台** | 核心业务逻辑与渲染 85%+ 复用，macOS 优先、Windows 无缝接入 | Rust Workspace 分层 + `platform-api` Trait 抽象层隔离 OS 原生能力 |

---

## 2. 总体架构设计（方案 A：Rust 统一核心 + GPU UI + 薄原生胶水）

```text
NullShot/
├── Cargo.toml                     # Rust Workspace 根配置
├── docs/
│   └── technical-design.md        # 本文档
├── scripts/
│   └── bundle-macos.sh            # 打包 NullShot.app + 本地签名脚本
├── crates/
│   ├── platform-api/              # 跨平台 Trait 与共享数据类型（PhysicalRect, RgbaImage, OcrBlock 等）
│   ├── core-redact/               # 纯 Rust 防 AI 打码引擎（零信息算法 + 敏感信息自动发现 + OCR 安全外扩）
│   ├── core-stitch/               # 纯 Rust 滚动截图拼接引擎（固定栏剔除 + NCC/梯度对齐 + 无缝拼接）
│   ├── core-engine/               # 纯 Rust 截图编辑核心（矢量标注、撤销/重做栈、状态机、无痕净化导出）
│   ├── platform-macos/            # macOS 原生适配层（ScreenCaptureKit / Vision / VideoToolbox / AppKit）
│   ├── platform-windows/          # Windows 原生适配层骨架（Phase 3：WGC / WinRT OCR / Media Foundation）
│   └── nullshot-app/              # 主程序：GPU 渲染画布、胶囊悬浮工具栏、贴图浮窗、录屏控制台、托盘与热键
```

### 2.1 坐标系规范（规避跨平台多屏混合 DPI 偏移）
- **`PhysicalPixel`**：所有截图原始像素、防 AI 打码销毁区、滚动拼接、OCR 边界框、导出裁剪均采用物理像素坐标。
- **`LogicalPoint`**：UI 悬浮工具栏、鼠标交互和窗口布局采用逻辑点坐标，在渲染边界按显示器 `scale_factor` 显式换算。

---

## 3. 核心模块详细设计

### 3.1 防 AI 不可逆打码引擎 (`crates/core-redact`)

传统马赛克（均值下采样）与高斯模糊（线性卷积）在 Depix 字典攻击和 Diffusion 超分模型面前已彻底失效。NullShot 采用**编辑期非破坏性矢量预览 + 导出期不可逆像素销毁**双阶段管线，确保数学意义上不可还原：

1. **五种防 AI 打码模式（全部零互信息）**
   - **`SolidBlock`（纯色硬遮盖）**：使用纯黑/自定义高对比色彻底覆写选区像素。
   - **`SmartErase`（智能背景无痕擦除）**：仅采样选区**外围 2~4px 环带**的中位数颜色（或双线性边界色插值），**绝不读取选区内部任何像素**，实现自然“无痕抹除”。
   - **`FakeMosaic`（零信息伪马赛克）**：视觉上保留经典马赛克格子质感，但每个格子的颜色完全由加密安全伪随机数生成器（`ChaCha20Rng` + `getrandom`）结合外部背景色板与可控扰动合成，**与原选区像素互信息严格为 0**。
   - **`FrostedNoise`（零信息伪磨砂噪点）**：利用外围采样色 + CSPRNG 多频随机噪声生成柔和毛玻璃观感，不依赖原内容轮廓。
   - **`SemanticMask`（语义脱敏 + 长度扰动）**：擦除原内容后填充统一风格占位条纹/色块，并可选开启 **Length Jitter（随机向右延伸 `8~32px` 或整段拉齐）**，连“原文本长度/字符数”侧信道信息一并消除。

2. **防边缘漏字与自动安全护栏**
   - **OCR 边界智能吸附 + Safe Padding**：启用后，当打码区域与本地 OCR 识别出的文字框相交时，自动扩展至整词/整行外接矩形并额外增加 `4px` 安全边距，彻底杜绝手抖露出 `g/y/p/t/l` 上下笔画导致 AI 补全。
   - **敏感信息一键扫描打码（Auto-Redact）**：基于 `regex` + 香农熵（Shannon Entropy）检测，一键发现并批量销毁截图中的：
     - API Keys / Tokens（`sk-...`, `ghp_...`, `AKIA...`, `AIza...`, Bearer JWT 等）
     - 手机号（中国大陆/国际格式）、邮箱地址、身份证号、银行卡号
     - IPv4/内网地址、常见 `password=` / `secret=` / `token=` 键值对

3. **导出级隐私净化（防 `aCropalypse` 原图泄漏）**
   - 导出 PNG / JPEG 或写入系统剪贴板时，由 `core-engine` 创建全新的干净 RGBA 缓冲区并重新渲染所有图层与销毁打码，再用纯 Rust 编码器直接输出最小合法图片流，**剥离全部 EXIF / XMP / tEXt / iTXt / 裁剪外冗余数据**。

---

### 3.2 滚动截图拼接引擎 (`crates/core-stitch`)

100% 纯 Rust 实现，天然跨 macOS / Windows 复用：

1. **双模式采集**
   - **手动滚动实时拼接（默认，通用性最高）**：用户在选区内自由滚动，引擎以固定间隔抓取新帧并实时判断位移和拼接。
   - **自动滚动采集**：调用平台层滚轮事件注入（macOS `CGEventCreateScrollWheelEvent` / Windows `SendInput`），检测到连续多帧无变化后自动停止。
2. **核心算法管线**
   - **固定顶栏/底栏自动剔除（Sticky Header/Footer Detection）**：对相邻两帧按行计算平均绝对差分（Row-wise MAD），自动锁定顶部和底部保持静止的固定导航栏/聊天输入框，动态收缩有效变动区（ROI）。
   - **快速位移匹配**：在 ROI 区域提取水平亮度投影特征 + 采样网格块的 **归一化互相关（NCC）** 粗搜与精搜，算出精确垂直位移 `dy`（支持向下滚动主路径，兼容轻微回滚去重）。
   - **低纹理/重复内容保护**：匹配相关性低于安全阈值时跳过异常帧或回退全行带状验证，避免错位重影。
   - **无缝拼接与结果导出**：按偏移裁剪非重叠新区域追加至画布底部，结束时自动补回首帧顶栏与末帧底栏。

---

### 3.3 硬件加速轻量录屏（Phase 2）

核心原则：**硬件编码直写磁盘，内存恒定低位，支持录屏实时防 AI 遮挡**。

- **macOS (`platform-macos`)**：
  - 捕获：`ScreenCaptureKit`（`SCStream`）同步输出视频帧（`CMSampleBuffer`）与可选系统音频。
  - 编码：`AVAssetWriter` + `VideoToolbox`（H.264 / HEVC 硬件编码），实时直写 `.mp4`，CPU 占用极低。
  - **实时隐私遮罩**：支持在开始录屏前在选区内划定“永久遮挡区”，编码前直接在像素缓冲区用零信息纯色/伪马赛克覆盖，录完即可安全分享。
  - **GIF 导出**：纯 Rust 流式降帧率（12~15fps）+ 自适应调色板编码导出轻量 `.gif`。
- **Windows (`platform-windows`，Phase 3)**：
  - `Windows.Graphics.Capture (WGC)` + `WASAPI Loopback` → `Media Foundation (IMFSinkWriter)` 硬件编码直写 `.mp4`。

---

### 3.4 离线零体积 OCR 与二维码识别

- **macOS**：直接调用系统原生 **Apple Vision Framework**（`VNRecognizeTextRequest` + `VNDetectBarcodesRequest`），硬件走 Apple Silicon 神经引擎（ANE），支持中英混排和代码识别，返回文本及精确归一化边界框（同时赋能**文本提取**与**防 AI 打码安全吸附**），安装包体积增加 `0 MB`。
- **Windows（Phase 3）**：默认优先调用 WinRT `Windows.Media.Ocr` + 纯 Rust `rqrr` 二维码识别；后续提供可选按需下载的 ONNX PP-OCR 插件包。

---

### 3.5 UI 交互与极简胶囊悬浮工具栏 (`crates/nullshot-app`)

对标极简高效率工具栏风格，三段式直观分组：

```text
[ 矩形 | 圆形 | 直线 | 箭头 | 画笔 | 文字 | 序号标签 ]
  | [ 伪马赛克 | 无痕擦除 | 纯色硬遮盖 | 自动脱敏扫描 | 贴图 | OCR | 二维码 | 滚动长图 | 录屏 ]
  | [ 撤销 | 重做 | 保存 | 取消(×) | 复制(✓) ]
```

- **渲染架构**：`eframe` / `egui` + `wgpu` 后端（macOS 走 Metal，Windows 走 DX12），4K/5K 视网膜屏高帧率无卡顿。
- **贴图（Pin to Screen）**：支持将任意已打码/标注的截图生成独立无边框置顶浮窗，支持滚轮缩放、拖拽移动、透明度调节、`ESC` 关闭。
- **窗口与全局交互**：
  - 菜单栏常驻极简托盘图标 + 全局快捷键唤起。
  - macOS 原生桥接设置 `NSWindow` 浮层层级与 `CanJoinAllSpaces | FullScreenAuxiliary`，确保全屏应用下不切换桌面即可直接截图。

---

## 4. 实施里程碑（本次完整实施 Phase 1 + Phase 2）

### Phase 1：macOS 核心闭环
- [x] Workspace 搭建与 `platform-api` 跨平台抽象层
- [x] `core-redact`：5 种零信息防 AI 打码算法 + OCR 安全边距外扩 + 敏感信息自动扫描 + 单元测试验证零互信息
- [x] `core-engine`：矢量标注（矩形/圆形/直线/箭头/画笔/文字/序号）、撤销/重做栈、无痕元数据剥离 PNG/JPEG 导出
- [x] `platform-macos`：Objective-C 原生桥接（`ScreenCaptureKit` 截屏、窗口列表吸附、`Apple Vision` OCR + 二维码、`NSPasteboard` 剪贴板、滚轮事件注入、`NSWindow` 全屏浮层增强）
- [x] `nullshot-app`：GPU 渲染截图选区画布 + 三段式胶囊工具栏 + 实时放大镜/取色 + 贴图浮窗 + 菜单栏托盘 + 全局快捷键

### Phase 2：滚动截图 + 硬件录屏 + 自动脱敏闭环
- [x] `core-stitch`：固定顶栏/底栏剔除 + NCC 快速位移匹配 + 无缝长图拼接 + 合成样本单元测试
- [x] `platform-macos` 录屏管线：`ScreenCaptureKit` + `AVAssetWriter` / `VideoToolbox` H.264 硬件编码 MP4 + 实时防 AI 遮挡区 + 纯 Rust GIF 导出
- [x] UI 整合：滚动截图模式（手动实时拼接 + 自动滚动）、区域录屏控制条（计时/暂停/停止/遮挡区）、敏感信息一键自动打码入口、OCR/二维码结果悬浮面板
- [x] `scripts/bundle-macos.sh`：构建 `NullShot.app`（含 `Info.plist` 权限说明与 ad-hoc 签名），端到端编译与测试验证

### Phase 3：Windows 端扩展（后续）
- [ ] 在 `crates/platform-windows` 实现 `PlatformBackend` Trait（WGC/DXGI + Media Foundation + WinRT OCR + PerMonitorV2 DPI）
- [ ] Windows 打包脚本与双端 CI

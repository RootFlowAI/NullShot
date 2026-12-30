# NullShot

**Instant capture. Zero trace.**

基于 Rust + GPU (`wgpu`) 的极速轻量跨平台（macOS 优先，架构兼容 Windows）截图、滚动长图、硬件录屏、离线 OCR 与**防 AI 不可逆打码**工具。

## 核心特性

- **防 AI 不可逆打码引擎 (`core-redact`)**：
  - `SmartErase` 智能背景无痕擦除（仅采样外围边界，绝不读取选区内部像素）
  - `FakeMosaic` 零信息伪马赛克（CSPRNG 加密随机色块，与原像素互信息严格为 0）
  - `FrostedNoise` 零信息伪磨砂噪点
  - `SolidBlock` 纯色硬遮盖 & `SemanticMask` 语义脱敏（支持长度随机抖动）
  - **OCR 边界智能吸附 + 4px 安全边距**，防止露笔画被 AI 还原
  - **敏感信息一键扫描**（API Key / JWT / 手机号 / 邮箱 / IP / 密码字段）
  - **导出级隐私净化**：重编码剥离 EXIF/XMP/多余 Chunk，杜绝原图泄漏
- **极速截图与标注**：区域/窗口智能吸附、矩形/圆形/直线/箭头/画笔/文字/序号、三段式胶囊悬浮工具栏、放大镜取色、贴图（Pin to Screen）
- **滚动截图 (`core-stitch`)**：自动识别并剔除固定顶栏/底栏，支持手动实时拼接与自动滚动
- **硬件加速录屏**：macOS `ScreenCaptureKit` + `VideoToolbox` H.264 直写 MP4、支持 GIF 导出与录屏实时防 AI 遮挡区
- **零体积离线 OCR & 二维码**：直调 macOS Apple Vision（ANE 神经引擎），支持中英混排与代码识别

## 构建与运行（macOS）

```bash
# 运行全部单元测试（含零互信息打码验证、滚动拼接验证、元数据净化验证）
cargo test --workspace

# 编译并打包 NullShot.app
bash scripts/bundle-macos.sh

# 运行
open dist/NullShot.app
```

详细技术架构见 [docs/technical-design.md](docs/technical-design.md)。

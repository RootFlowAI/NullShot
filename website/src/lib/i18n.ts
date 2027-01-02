export type Lang = 'zh' | 'en';

export interface Copy {
  nav: {
    pipeline: string;
    redaction: string;
    watermark: string;
    workflow: string;
    download: string;
  };
  theme: {
    system: string;
    light: string;
    dark: string;
  };
  hero: {
    eyebrow: string;
    titleLine1: string;
    titleLine2: string;
    subtitle: string;
    downloadMac: string;
    downloadWin: string;
    viewGithub: string;
    metaLine: string;
    stageHint: string;
    loupeHint: string;
    modeFakeMosaic: string;
    modeSmartErase: string;
    modeSemantic: string;
    resetStage: string;
    autoScanBtn: string;
    scannedToast: string;
  };
  pipeline: {
    eyebrow: string;
    title: string;
    subtitle: string;
    depthLabel: string;
    exploded: string;
    stacked: string;
    layers: Array<{
      id: string;
      code: string;
      title: string;
      metric: string;
      desc: string;
    }>;
  };
  redactionLab: {
    eyebrow: string;
    title: string;
    subtitle: string;
    attackToggle: string;
    attackActive: string;
    leftBadge: string;
    rightBadge: string;
    leftMetric: string;
    rightMetric: string;
    leftExif: string;
    rightExif: string;
    attackWarnLeft: string;
    attackSafeRight: string;
    proofs: Array<{ title: string; desc: string }>;
  };
  watermarkLab: {
    eyebrow: string;
    title: string;
    subtitle: string;
    tabSandbox: string;
    tabVerify: string;
    payloadLabel: string;
    keyLabel: string;
    embedBtn: string;
    extractBtn: string;
    resetBtn: string;
    attackJpeg: string;
    attackCrop: string;
    attackBright: string;
    psnrLabel: string;
    statusClean: string;
    statusEmbedded: string;
    statusDecoded: string;
    statusFailed: string;
    dropTitle: string;
    dropSub: string;
    privacyNote: string;
  };
  workflow: {
    eyebrow: string;
    title: string;
    subtitle: string;
    cards: Array<{
      tag: string;
      title: string;
      desc: string;
      stat: string;
    }>;
  };
  specs: {
    eyebrow: string;
    title: string;
    subtitle: string;
    columns: [string, string, string];
    rows: Array<[string, string, string]>;
  };
  download: {
    eyebrow: string;
    title: string;
    subtitle: string;
    macTitle: string;
    macSub: string;
    winTitle: string;
    winSub: string;
    allReleases: string;
    footerNote: string;
  };
}

export const COPY: Record<Lang, Copy> = {
  zh: {
    nav: {
      pipeline: '四层管线',
      redaction: '防 AI 打码',
      watermark: '暗水印验真',
      workflow: '原生能力',
      download: '下载',
    },
    theme: {
      system: '跟随系统',
      light: '浅色',
      dark: '深色',
    },
    hero: {
      eyebrow: 'RUST + METAL / DX12 · 15 MB · GPL-3.0 开源',
      titleLine1: '一帧定格，',
      titleLine2: '隐私无痕。',
      subtitle:
        '原生跨平台截图、滚动长图、硬件录屏、防 AI 不可逆打码与 2D-DCT 隐形暗水印。无 Electron 臃肿，零云端上传，一切在本地毫秒完成。',
      downloadMac: '下载 macOS 版',
      downloadWin: '下载 Windows 版',
      viewGithub: 'GitHub 源码',
      metaLine: 'macOS 14+ (Apple Silicon) · Windows 10/11 (x64) · 零遥测',
      stageHint: '在下方取景框移动鼠标体验智能吸附与像素放大镜，点击敏感区域立即执行零互信息销毁',
      loupeHint: '11×11 放大镜',
      modeFakeMosaic: '伪马赛克',
      modeSmartErase: '无痕擦除',
      modeSemantic: '斜纹遮挡',
      resetStage: '还原样图',
      autoScanBtn: '一键脱敏',
      scannedToast: '已自动识别并销毁 4 处敏感信息（含头像/密钥/手机号）',
    },
    pipeline: {
      eyebrow: 'OPTICAL PIPELINE · 2.5D 光学图层拆解',
      title: '一张截图背后的四层安全管线',
      subtitle:
        '滚动页面或拖动景深滑杆，看 NullShot 如何在单次导出内完成零延迟采集、不可逆像素销毁、频域暗水印与无元数据纯净编码。',
      depthLabel: '图层展开度',
      exploded: '2.5D 展开',
      stacked: '合层视图',
      layers: [
        {
          id: 'raw',
          code: 'LAYER 00 · GPU CAPTURE',
          title: '零预抓屏原生帧采集',
          metric: '< 16 ms 唤起',
          desc: '直连 macOS ScreenCaptureKit 与 Windows Graphics Capture，透明选区即划即截，不会打断悬停菜单与下拉框。',
        },
        {
          id: 'redact',
          code: 'LAYER 01 · CORE-REDACT',
          title: 'ChaCha20 零互信息销毁层',
          metric: 'I(X;Y) = 0.000 bits',
          desc: '绝不读取选区内部像素，仅采样外围背景色并由加密随机数重绘，配合防字数推断长度扰动，AI 超分无从下手。',
        },
        {
          id: 'watermark',
          code: 'LAYER 02 · 2D-DCT MATRIX',
          title: '128×128 频域隐形暗水印',
          metric: 'PSNR > 42 dB · 抗任意裁剪',
          desc: '在 8×8 亮度 DCT 中频系数对嵌入 CRC-16 加密数据包并按 128×128 平铺，经微信二次压缩或截掉半张图仍可完整溯源。',
        },
        {
          id: 'export',
          code: 'LAYER 03 · CLEAN STREAM',
          title: '无元数据纯净编码流',
          metric: 'EXIF / XMP = 0 B',
          desc: '全新编码流剥离全部设备、色彩配置与历史编辑元数据，可选美化外壳与抗 AI 自适应反色明水印。',
        },
      ],
    },
    redactionLab: {
      eyebrow: 'ANTI-AI REDACTION LAB · 现场对比实验',
      title: '传统模糊能被 AI 还原，NullShot 从根源销毁',
      subtitle:
        '拖动中间对比杆，并开启「模拟 AI 超分还原」——看看传统高斯模糊如何泄露密钥，而 NullShot 的零原图采样打码如何保持零互信息。',
      attackToggle: '模拟 AI 超分还原攻击',
      attackActive: 'AI 还原攻击运行中',
      leftBadge: '传统高斯模糊 / 均值马赛克',
      rightBadge: 'NullShot core-redact',
      leftMetric: '互信息 I(X;Y) ≈ 3.84 bits/px · 可逆',
      rightMetric: '互信息 I(X;Y) = 0.000 bits/px · 不可逆',
      leftExif: '泄露元数据：42 项 EXIF / ICC / 设备序列号',
      rightExif: '导出元数据：0 bytes（全新纯净流）',
      attackWarnLeft: '⚠ 均值像素保留低频轮廓，扩散模型可重建原始密钥',
      attackSafeRight: '✓ 原像素已彻底覆写，重构输出仅为 100% 加密噪声',
      proofs: [
        {
          title: '零原图采样',
          desc: '算法接口甚至不读取框内像素，从数学上杜绝任何像素残留或均值泄露。',
        },
        {
          title: '防字数与侧信道',
          desc: '自动贴合文字墨迹边界消除露边，同时引入随机宽度扰动，防止按框长反推字符数。',
        },
        {
          title: '词级敏感扫描 + 聊天脱敏',
          desc: '本地离线精准定位 API Key、JWT、手机号与群聊头像/昵称，只打敏感词不误伤正文。',
        },
      ],
    },
    watermarkLab: {
      eyebrow: 'LIVE 2D-DCT ENGINE · 浏览器同源实测',
      title: '在浏览器里直接虐测 NullShot 暗水印',
      subtitle:
        '本页内置与桌面端 Rust core-watermark 逐比特一致的 2D-DCT 引擎（纯本地运算，零网络上传）。你可以现场嵌入、压成微信画质、裁掉一半再解码，甚至直接拖入 NullShot 实拍图验真。',
      tabSandbox: '交互压测台',
      tabVerify: '拖入实图验真',
      payloadLabel: '溯源暗水印内容（≤ 28 字节）',
      keyLabel: '专属验真密钥',
      embedBtn: '1. 嵌入 2D-DCT 暗水印',
      extractBtn: '2. 提取并校验 CRC-16',
      resetBtn: '重置画布',
      attackJpeg: '微信 JPEG 压缩 (Q=72)',
      attackCrop: '非对齐裁剪 42%',
      attackBright: '亮度 +12% 偏移',
      psnrLabel: '肉眼不可见度 PSNR',
      statusClean: '等待嵌入：点击左侧「嵌入 2D-DCT 暗水印」开始实时编码。',
      statusEmbedded: '已写入 128×128 频域矩阵，肉眼无差别。现在可以点击上方按钮反复压缩/裁剪它。',
      statusDecoded: 'CRC-16 校验通过 · 溯源信息已完整还原',
      statusFailed: '未检测到匹配当前密钥的有效暗水印（密钥错误或画幅小于 128×128）。',
      dropTitle: '拖入任意 NullShot 导出的 PNG / JPEG 截图',
      dropSub: '或点击选择文件 · 全部 2D-DCT 解码均在你的浏览器内存中离线完成',
      privacyNote: '100% 本地浏览器解码 · 图片不会离开你的设备',
    },
    workflow: {
      eyebrow: 'NATIVE WORKFLOW · 不止打码与水印',
      title: '把高频桌面动作做到顺手无感',
      subtitle: '不塞鸡肋功能，每一项都按原生系统级体验反复打磨。',
      cards: [
        {
          tag: 'CORE-STITCH',
          title: '滚动长截图，自动剔除固定栏',
          desc: '中视口拼接与活跃滚屏列检测，自动剥离固定顶栏、底栏与悬浮按钮；滚完即可在悬浮条一键复制，零跳转。',
          stat: '自动 + 手动双模式',
        },
        {
          tag: 'VIDEOTOOLBOX / MF',
          title: '60fps 硬件录屏与无损裁剪',
          desc: '系统音频、麦克风、圆形摄像头画中画、按键 HUD 与实时水印烧录；录完即刻拖动蓝柄掐头去尾并压缩分享。',
          stat: 'MP4 + 并行量化 GIF',
        },
        {
          tag: 'PIN TO SCREEN',
          title: '贴图置顶、贴图内标注与鼠标穿透',
          desc: '⌘⇧P 一键将剪贴板钉在屏幕最前，滚轮缩放、透明对照、直接画笔打码，开启穿透后点击直达底层窗口。',
          stat: '多屏无感跨屏',
        },
        {
          tag: 'VISION ANE / WINRT',
          title: '零体积离线 OCR 与拖出画廊',
          desc: '直接调用系统神经引擎识别中英文字与二维码，零内置模型体积；历史缩略图支持直接拖进微信、飞书或浏览器。',
          stat: '0 MB 模型开销',
        },
      ],
    },
    specs: {
      eyebrow: 'ARCHITECTURE · 工程规格对比',
      title: '为什么值得换掉 Electron 截图工具',
      subtitle: '没有后台常驻 Chromium，也没有强制订阅和遥测上报。',
      columns: ['规格项', 'NullShot (Rust 原生)', '传统 Electron / 商业工具'],
      rows: [
        ['安装包体积', '~15 MB 原生二进制', '120 – 300 MB (含 Chromium)'],
        ['防 AI 打码', '零原图采样 + 长度扰动 + 去元数据', '普通模糊/像素化（可被 AI 还原）'],
        ['隐形溯源暗水印', '2D-DCT 专属密钥 + 抗压缩/任意裁剪', '无，或依赖云端账号绑定'],
        ['离线 OCR & 隐私', '100% 本地系统引擎，零遥测零上传', '常需联网 API 或内置数百 MB 模型'],
        ['系统支持', 'macOS 14+ & Windows 10/11', '单平台独占或高价年费订阅'],
        ['开源协议', 'GPL-3.0 完全开源可审计', '闭源黑盒'],
      ],
    },
    download: {
      eyebrow: 'GET NULLSHOT · 开源免费下载',
      title: '装上即用，不留痕迹。',
      subtitle: '所有构建均由 GitHub Actions 公开透明编译，macOS 与 Windows 1:1 同步维护。',
      macTitle: 'macOS 14+ (Apple Silicon)',
      macSub: '原生 ScreenCaptureKit / VideoToolbox / Apple Vision · 拖拽安装的 .dmg',
      winTitle: 'Windows 10 / 11 (x64)',
      winSub: '原生 WGC / Media Foundation / WinRT OCR · 解压即用的绿色 .zip',
      allReleases: '查看全部历史版本与校验值',
      footerNote: '基于 GPL-3.0 开源 · Rust + wgpu · 由 RootFlowAI 维护',
    },
  },
  en: {
    nav: {
      pipeline: 'Pipeline',
      redaction: 'Anti-AI Redact',
      watermark: 'DCT Verify',
      workflow: 'Workflow',
      download: 'Download',
    },
    theme: {
      system: 'System',
      light: 'Light',
      dark: 'Dark',
    },
    hero: {
      eyebrow: 'RUST + METAL / DX12 · 15 MB · GPL-3.0 OPEN SOURCE',
      titleLine1: 'Instant capture.',
      titleLine2: 'Zero trace.',
      subtitle:
        'Native cross-platform screenshot, scrolling stitch, hardware recorder, mathematically irreversible anti-AI redaction, and 2D-DCT blind watermarking. Zero Electron bloat, zero telemetry.',
      downloadMac: 'Download for macOS',
      downloadWin: 'Download for Windows',
      viewGithub: 'View on GitHub',
      metaLine: 'macOS 14+ (Apple Silicon) · Windows 10/11 (x64) · 100% Offline',
      stageHint:
        'Move across the viewfinder for live window snap & 11×11 pixel loupe — click any sensitive region to destroy pixels with zero mutual information',
      loupeHint: '11×11 LOUPE',
      modeFakeMosaic: 'Fake Mosaic',
      modeSmartErase: 'Smart Erase',
      modeSemantic: 'Semantic Hatch',
      resetStage: 'Reset',
      autoScanBtn: 'Auto Redact',
      scannedToast: 'Auto-detected & destroyed 4 sensitive spans (avatar, API key, phone, IP)',
    },
    pipeline: {
      eyebrow: 'OPTICAL PIPELINE · 2.5D LAYER DISSECTION',
      title: 'Four security planes inside every single capture',
      subtitle:
        'Scroll or scrub the optical depth slider to inspect how NullShot separates raw frame capture, zero-MI pixel destruction, 2D-DCT watermarking, and metadata-free encoding.',
      depthLabel: 'Optical Depth',
      exploded: '2.5D Exploded',
      stacked: 'Flat Composite',
      layers: [
        {
          id: 'raw',
          code: 'LAYER 00 · GPU CAPTURE',
          title: 'Zero-Freeze Native Framebuffer',
          metric: '< 16 ms invoke',
          desc: 'Direct macOS ScreenCaptureKit and Windows Graphics Capture integration keeps hover menus and dropdowns alive while you select.',
        },
        {
          id: 'redact',
          code: 'LAYER 01 · CORE-REDACT',
          title: 'ChaCha20 Zero-MI Destruction',
          metric: 'I(X;Y) = 0.000 bits',
          desc: 'Never reads interior pixels. Synthesizes cover blocks solely from exterior ring colors with length jitter so AI super-resolution recovers nothing.',
        },
        {
          id: 'watermark',
          code: 'LAYER 02 · 2D-DCT MATRIX',
          title: '128×128 Blind Frequency Grid',
          metric: 'PSNR > 42 dB · Crop-proof',
          desc: 'Embeds a keyed CRC-16 forensic packet across mid-frequency 8×8 DCT pairs, surviving JPEG/WeChat re-encoding and arbitrary crops.',
        },
        {
          id: 'export',
          code: 'LAYER 03 · CLEAN STREAM',
          title: 'Metadata-Purged Export Stream',
          metric: 'EXIF / XMP = 0 B',
          desc: 'Fresh encoder stream strips all EXIF, XMP, ICC, and software chunks, with optional beautifier frames and adaptive anti-AI visible overlays.',
        },
      ],
    },
    redactionLab: {
      eyebrow: 'ANTI-AI REDACTION LAB · LIVE COMPARISON',
      title: 'Blur leaks to AI. NullShot destroys at the bit level.',
      subtitle:
        'Drag the divider and toggle "Simulate AI Reconstruction" to see how Gaussian blur leaks credentials while NullShot keeps mutual information strictly at zero.',
      attackToggle: 'Simulate AI Reconstruction Attack',
      attackActive: 'AI Attack Active',
      leftBadge: 'Gaussian Blur / Mean Pixelation',
      rightBadge: 'NullShot core-redact',
      leftMetric: 'Mutual Info I(X;Y) ≈ 3.84 bits/px · Reversible',
      rightMetric: 'Mutual Info I(X;Y) = 0.000 bits/px · Irreversible',
      leftExif: 'Leaked Metadata: 42 EXIF / ICC / Device tags',
      rightExif: 'Exported Metadata: 0 bytes (Clean Stream)',
      attackWarnLeft: '⚠ Averaged pixels preserve low-frequency structure — AI recovers text',
      attackSafeRight: '✓ Original pixels overwritten — reconstruction yields 100% noise',
      proofs: [
        {
          title: 'Zero Interior Sampling',
          desc: 'Redaction kernels never read pixels inside the target box, eliminating statistical leakage by construction.',
        },
        {
          title: 'Length & Ink-Edge Guard',
          desc: 'Snaps to glyph ink boundaries to prevent clipped strokes while jittering width to block character-count inference.',
        },
        {
          title: 'Word-Precise & Chat Privacy',
          desc: 'Offline detector redacts API keys, JWTs, phone numbers, plus group-chat avatars and nicknames without touching normal text.',
        },
      ],
    },
    watermarkLab: {
      eyebrow: 'LIVE 2D-DCT ENGINE · BIT-EXACT IN BROWSER',
      title: 'Stress-test NullShot blind watermarking right here',
      subtitle:
        'Powered by a bit-exact port of Rust core-watermark running 100% locally in your browser. Embed a trace ID, crush it with JPEG compression, crop away 42%, and still recover it — or drop any real NullShot PNG to verify.',
      tabSandbox: 'Interactive Stress Test',
      tabVerify: 'Verify Real Image',
      payloadLabel: 'Forensic Payload (≤ 28 bytes)',
      keyLabel: 'Secret Verification Key',
      embedBtn: '1. Embed 2D-DCT Watermark',
      extractBtn: '2. Extract & Verify CRC-16',
      resetBtn: 'Reset Canvas',
      attackJpeg: 'WeChat JPEG (Q=72)',
      attackCrop: 'Unaligned 42% Crop',
      attackBright: '+12% Brightness Shift',
      psnrLabel: 'Imperceptibility PSNR',
      statusClean: 'Ready: click "Embed 2D-DCT Watermark" to encode the frequency tiles.',
      statusEmbedded: 'Embedded across 128×128 DCT tiles. Now torture the image above and extract.',
      statusDecoded: 'CRC-16 Verified · Hidden trace payload recovered intact',
      statusFailed: 'No valid watermark matched this secret key (wrong key or smaller than 128×128).',
      dropTitle: 'Drop any PNG / JPEG exported by NullShot desktop',
      dropSub: 'Or click to browse · All 2D-DCT decoding runs strictly offline in browser memory',
      privacyNote: '100% Local Decoding · Your image never leaves this device',
    },
    workflow: {
      eyebrow: 'NATIVE WORKFLOW · BUILT FOR SPEED',
      title: 'Every desktop capture flow, refined to zero friction',
      subtitle: 'No filler toggles. Every tool is built on native OS frameworks.',
      cards: [
        {
          tag: 'CORE-STITCH',
          title: 'Scrolling Stitch Without Sticky Clutter',
          desc: 'Mid-viewport splicing and active column detection strip fixed headers, footers, and floating buttons — copy straight from the HUD.',
          stat: 'Auto + Manual Scroll',
        },
        {
          tag: 'VIDEOTOOLBOX / MF',
          title: '60fps Hardware Recorder & Trim',
          desc: 'System audio, mic, circular webcam PiP, live keystroke HUD, and real-time watermark burn-in with instant lossless trim and compression.',
          stat: 'MP4 + Parallel GIF',
        },
        {
          tag: 'PIN TO SCREEN',
          title: 'Floating Pins & Click-Through Mode',
          desc: 'Pin clipboard images above all windows with ⌘⇧P, scale via scroll wheel, annotate in-place, or toggle mouse click-through.',
          stat: 'Seamless Multi-Monitor',
        },
        {
          tag: 'VISION ANE / WINRT',
          title: 'Zero-Bundle Offline OCR & Drag Gallery',
          desc: 'Uses Apple Neural Engine / WinRT for instant bilingual OCR and QR scanning with 0 MB bundled models. Drag history cards straight into chat.',
          stat: '0 MB Model Footprint',
        },
      ],
    },
    specs: {
      eyebrow: 'ARCHITECTURE · SPECIFICATION',
      title: 'Why switch from Electron screenshot tools',
      subtitle: 'No background Chromium runtime, no subscription wall, no telemetry.',
      columns: ['Metric', 'NullShot (Native Rust)', 'Electron / Proprietary Tools'],
      rows: [
        ['Binary Size', '~15 MB native bundle', '120 – 300 MB (Chromium runtime)'],
        ['Anti-AI Redaction', 'Zero interior sampling + EXIF purge', 'Standard blur / pixelation (reversible)'],
        ['Blind Watermark', 'Keyed 2D-DCT · crop & JPEG resilient', 'None, or cloud account lock-in'],
        ['Offline OCR', '100% native OS engine · zero telemetry', 'Cloud APIs or 200+ MB local models'],
        ['Platforms', 'macOS 14+ & Windows 10/11', 'Single-OS lock-in or annual fees'],
        ['License', 'GPL-3.0 Open Source & auditable', 'Closed-source binary'],
      ],
    },
    download: {
      eyebrow: 'GET NULLSHOT · FREE & OPEN SOURCE',
      title: 'Install once. Capture cleanly.',
      subtitle: 'Reproducible builds compiled directly via GitHub Actions for macOS and Windows.',
      macTitle: 'macOS 14+ (Apple Silicon)',
      macSub: 'Native ScreenCaptureKit / VideoToolbox / Apple Vision · .dmg installer',
      winTitle: 'Windows 10 / 11 (x64)',
      winSub: 'Native WGC / Media Foundation / WinRT OCR · Portable .zip bundle',
      allReleases: 'Browse all releases & checksums',
      footerNote: 'GPL-3.0 Open Source · Rust + wgpu · Maintained by RootFlowAI',
    },
  },
};

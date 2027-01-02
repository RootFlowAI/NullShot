import { useEffect, useRef, useState, useCallback } from 'react';
import { RotateCcw, Sparkles, Crosshair } from 'lucide-react';
import type { Copy, Lang } from '../lib/i18n';
import { applyZeroMiRedaction, type RedactMode } from '../lib/redactEngine';

interface RedactionPlaygroundProps {
  copy: Copy;
  lang: Lang;
  isDark: boolean;
}

interface TargetZone {
  id: string;
  labelZh: string;
  labelEn: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

const CANVAS_W = 880;
const CANVAS_H = 440;

const SENSITIVE_ZONES: TargetZone[] = [
  { id: 'api-key', labelZh: 'API 密钥', labelEn: 'API Key', x: 174, y: 146, w: 232, h: 28 },
  { id: 'phone', labelZh: '手机号', labelEn: 'Mobile', x: 174, y: 194, w: 168, h: 28 },
  { id: 'db-ip', labelZh: '内网数据库 IP', labelEn: 'Private DB Host', x: 174, y: 242, w: 184, h: 28 },
  { id: 'avatar-nick', labelZh: '聊天头像 + 昵称', labelEn: 'Chat Avatar & Nick', x: 544, y: 114, w: 164, h: 44 },
];

function drawBaseDesktopScene(ctx: CanvasRenderingContext2D, isDark: boolean) {
  // Subtle architectural studio wallpaper (zero neon)
  ctx.fillStyle = isDark ? '#111215' : '#E9ECF1';
  ctx.fillRect(0, 0, CANVAS_W, CANVAS_H);

  // Subtle calibration dots
  ctx.fillStyle = isDark ? 'rgba(255,255,255,0.05)' : 'rgba(28,28,30,0.06)';
  for (let gx = 20; gx < CANVAS_W; gx += 24) {
    for (let gy = 20; gy < CANVAS_H; gy += 24) {
      ctx.fillRect(gx, gy, 1.2, 1.2);
    }
  }

  // Left Window: Production .env Terminal Card
  const winX = 40;
  const winY = 46;
  const winW = 448;
  const winH = 310;

  ctx.save();
  ctx.shadowColor = isDark ? 'rgba(0,0,0,0.55)' : 'rgba(15,23,42,0.12)';
  ctx.shadowBlur = 24;
  ctx.shadowOffsetY = 10;
  ctx.fillStyle = '#181A20';
  roundRect(ctx, winX, winY, winW, winH, 12);
  ctx.fill();
  ctx.restore();

  ctx.strokeStyle = 'rgba(255,255,255,0.1)';
  ctx.lineWidth = 1;
  roundRect(ctx, winX + 0.5, winY + 0.5, winW - 1, winH - 1, 12);
  ctx.stroke();

  // Titlebar
  ctx.fillStyle = '#20232B';
  ctx.beginPath();
  ctx.roundRect(winX, winY, winW, 34, [12, 12, 0, 0]);
  ctx.fill();
  const dots = ['#FF5F56', '#FFBD2E', '#27C93F'];
  dots.forEach((col, i) => {
    ctx.fillStyle = col;
    ctx.beginPath();
    ctx.arc(winX + 18 + i * 16, winY + 17, 5, 0, Math.PI * 2);
    ctx.fill();
  });
  ctx.fillStyle = '#8B91A1';
  ctx.font = '500 11px "JetBrains Mono", monospace';
  ctx.fillText('.env.production — zsh', winX + 152, winY + 21);

  // Code contents
  ctx.font = '400 12.5px "JetBrains Mono", monospace';
  ctx.fillStyle = '#6B7280';
  ctx.fillText('# Production Cluster Credentials', winX + 24, winY + 70);

  const rows = [
    { key: 'API_KEY', val: 'sk-proj-9f8e7d6c5b4a3210', y: 164 },
    { key: 'MOBILE', val: '+86 138-0013-8000', y: 212 },
    { key: 'DB_HOST', val: '10.24.188.42:5432', y: 260 },
    { key: 'ENGINE', val: 'rust-wgpu-metal · offline', y: 308 },
  ];

  rows.forEach((r, idx) => {
    ctx.fillStyle = '#5BA8FF';
    ctx.fillText(r.key, winX + 24, r.y);
    ctx.fillStyle = '#6B7280';
    ctx.fillText('=', winX + 114, r.y);
    ctx.fillStyle = idx < 3 ? '#F3F4F6' : '#7D8596';
    ctx.fillText(r.val, winX + 140, r.y);
  });

  // Right Window: Chat Window (WeChat / Lark style)
  const chatX = 516;
  const chatY = 66;
  const chatW = 324;
  const chatH = 290;

  ctx.save();
  ctx.shadowColor = isDark ? 'rgba(0,0,0,0.45)' : 'rgba(15,23,42,0.10)';
  ctx.shadowBlur = 22;
  ctx.shadowOffsetY = 8;
  ctx.fillStyle = isDark ? '#1E1F24' : '#FFFFFF';
  roundRect(ctx, chatX, chatY, chatW, chatH, 12);
  ctx.fill();
  ctx.restore();

  ctx.strokeStyle = isDark ? 'rgba(255,255,255,0.09)' : 'rgba(28,28,30,0.1)';
  ctx.lineWidth = 1;
  roundRect(ctx, chatX + 0.5, chatY + 0.5, chatW - 1, chatH - 1, 12);
  ctx.stroke();

  // Chat header
  ctx.fillStyle = isDark ? '#25262C' : '#F4F5F7';
  ctx.beginPath();
  ctx.roundRect(chatX, chatY, chatW, 34, [12, 12, 0, 0]);
  ctx.fill();
  ctx.fillStyle = isDark ? '#D1D5DB' : '#26272B';
  ctx.font = '600 12px "Inter", -apple-system, sans-serif';
  ctx.fillText('Infra Ops (14)', chatX + 16, chatY + 21);

  // Avatar (geometric portrait silhouette so it looks crisp at 11x11 zoom)
  const avX = 548;
  const avY = 116;
  ctx.save();
  ctx.beginPath();
  ctx.roundRect(avX, avY, 40, 40, 8);
  ctx.clip();
  ctx.fillStyle = '#DCE6F2';
  ctx.fillRect(avX, avY, 40, 40);
  // Head + shoulders
  ctx.fillStyle = '#3B5998';
  ctx.beginPath();
  ctx.arc(avX + 20, avY + 40, 16, Math.PI, 0);
  ctx.fill();
  ctx.fillStyle = '#E8B89A';
  ctx.beginPath();
  ctx.arc(avX + 20, avY + 16, 8.5, 0, Math.PI * 2);
  ctx.fill();
  ctx.fillStyle = '#25272C';
  ctx.beginPath();
  ctx.arc(avX + 20, avY + 13, 8.5, Math.PI, 0);
  ctx.fill();
  ctx.restore();

  // Nickname (cleanly above bubble so redaction never grazes message text)
  ctx.fillStyle = isDark ? '#9CA3AF' : '#6B7280';
  ctx.font = '500 11.5px "Inter", -apple-system, sans-serif';
  ctx.fillText('Alex Chen · Ops', 598, 138);

  // Bubble 1
  ctx.fillStyle = isDark ? '#2B2D35' : '#F1F2F6';
  roundRect(ctx, 598, 168, 220, 62, 10);
  ctx.fill();
  ctx.fillStyle = isDark ? '#F3F4F6' : '#1F2329';
  ctx.font = '400 12px "Inter", -apple-system, sans-serif';
  ctx.fillText('Prod DB rotated. Send the', 610, 192);
  ctx.fillText('redacted screenshot ASAP.', 610, 214);

  // Outgoing green/blue bubble
  ctx.fillStyle = isDark ? '#1A4B8C' : '#007AFF';
  roundRect(ctx, 628, 246, 190, 56, 10);
  ctx.fill();
  ctx.fillStyle = '#FFFFFF';
  ctx.fillText('Done. Stripped EXIF &', 642, 270);
  ctx.fillText('embedded DCT trace.', 642, 290);

  // Status caption
  ctx.fillStyle = isDark ? '#6B7280' : '#8E8E93';
  ctx.font = '500 10.5px "JetBrains Mono", monospace';
  ctx.fillText('CLICK ANY HIGHLIGHTED SPAN TO REDACT', 40, 396);
}

function roundRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, r);
}

export function RedactionPlayground({ copy, lang, isDark }: RedactionPlaygroundProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const loupeRef = useRef<HTMLCanvasElement | null>(null);

  const [mode, setMode] = useState<RedactMode>('fake-mosaic');
  const [redactedIds, setRedactedIds] = useState<Record<string, RedactMode>>({});
  const [cursor, setCursor] = useState<{ x: number; y: number; inside: boolean }>({
    x: 240,
    y: 160,
    inside: false,
  });
  const [hoverZone, setHoverZone] = useState<TargetZone | null>(null);
  const [sampledHex, setSampledHex] = useState<string>('#181A20');
  const [toast, setToast] = useState<string | null>(null);

  const redrawCanvas = useCallback(
    (applied: Record<string, RedactMode>) => {
      const canvas = canvasRef.current;
      if (!canvas) return;
      const ctx = canvas.getContext('2d', { willReadFrequently: true });
      if (!ctx) return;
      drawBaseDesktopScene(ctx, isDark);
      for (const zone of SENSITIVE_ZONES) {
        const zMode = applied[zone.id];
        if (zMode) {
          applyZeroMiRedaction(ctx, zone.x, zone.y, zone.w, zone.h, zMode);
        }
      }
    },
    [isDark]
  );

  useEffect(() => {
    redrawCanvas(redactedIds);
  }, [redrawCanvas, redactedIds]);

  const updateLoupe = useCallback((cx: number, cy: number) => {
    const src = canvasRef.current;
    const loupe = loupeRef.current;
    if (!src || !loupe) return;
    const sctx = src.getContext('2d', { willReadFrequently: true });
    const lctx = loupe.getContext('2d');
    if (!sctx || !lctx) return;

    const half = 5; // 11x11 pixels
    const sx = Math.max(0, Math.min(CANVAS_W - 11, Math.round(cx) - half));
    const sy = Math.max(0, Math.min(CANVAS_H - 11, Math.round(cy) - half));
    const patch = sctx.getImageData(sx, sy, 11, 11);

    const cell = 10; // 110x110
    lctx.clearRect(0, 0, 110, 110);
    for (let py = 0; py < 11; py++) {
      for (let px = 0; px < 11; px++) {
        const idx = (py * 11 + px) * 4;
        const r = patch.data[idx];
        const g = patch.data[idx + 1];
        const b = patch.data[idx + 2];
        lctx.fillStyle = `rgb(${r},${g},${b})`;
        lctx.fillRect(px * cell, py * cell, cell, cell);
        if (px === 5 && py === 5) {
          const hex =
            '#' +
            [r, g, b]
              .map((v) => v.toString(16).padStart(2, '0'))
              .join('')
              .toUpperCase();
          setSampledHex(hex);
        }
      }
    }

    // Subtle pixel grid
    lctx.strokeStyle = 'rgba(128,128,128,0.22)';
    lctx.lineWidth = 0.5;
    for (let i = 1; i < 11; i++) {
      lctx.beginPath();
      lctx.moveTo(i * cell, 0);
      lctx.lineTo(i * cell, 110);
      lctx.stroke();
      lctx.beginPath();
      lctx.moveTo(0, i * cell);
      lctx.lineTo(110, i * cell);
      lctx.stroke();
    }

    // Center crosshair pixel highlight
    lctx.strokeStyle = '#007AFF';
    lctx.lineWidth = 2;
    lctx.strokeRect(5 * cell + 1, 5 * cell + 1, cell - 2, cell - 2);
  }, []);

  const handlePointerMove = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const x = ((e.clientX - rect.left) / rect.width) * CANVAS_W;
    const y = ((e.clientY - rect.top) / rect.height) * CANVAS_H;
    setCursor({ x, y, inside: true });
    const found =
      SENSITIVE_ZONES.find(
        (z) => x >= z.x - 6 && x <= z.x + z.w + 6 && y >= z.y - 6 && y <= z.y + z.h + 6
      ) ?? null;
    setHoverZone(found);
    updateLoupe(x, y);
  };

  const handleClick = () => {
    if (!hoverZone) return;
    setRedactedIds((prev) => ({
      ...prev,
      [hoverZone.id]: mode,
    }));
  };

  const handleAutoScan = () => {
    const next: Record<string, RedactMode> = {
      'api-key': mode,
      phone: mode === 'fake-mosaic' ? 'smart-erase' : mode,
      'db-ip': 'semantic-mask',
      'avatar-nick': 'fake-mosaic',
    };
    setRedactedIds(next);
    setToast(copy.hero.scannedToast);
    window.setTimeout(() => setToast(null), 3200);
  };

  const handleReset = () => {
    setRedactedIds({});
    setToast(null);
  };

  const redactedCount = Object.keys(redactedIds).length;

  return (
    <div className="ns-stage-shell overflow-hidden rounded-2xl">
      {/* Top Instrument Readout Bar */}
      <div
        className="flex flex-wrap items-center justify-between gap-2 border-b px-4 py-2.5 text-xs"
        style={{
          borderColor: 'var(--ns-border)',
          backgroundColor: 'var(--ns-subtle)',
        }}
      >
        <div className="flex items-center gap-2">
          <Crosshair className="h-3.5 w-3.5" style={{ color: 'var(--ns-accent)' }} />
          <span className="font-mono-tech text-[11px] font-medium" style={{ color: 'var(--ns-ink-secondary)' }}>
            NULLSHOT VIEWFINDER · {CANVAS_W}×{CANVAS_H}
          </span>
          {cursor.inside && (
            <span
              className="font-mono-tech hidden rounded px-1.5 py-0.5 text-[11px] sm:inline-block"
              style={{
                backgroundColor: 'var(--ns-surface)',
                color: 'var(--ns-ink)',
                border: '1px solid var(--ns-border)',
              }}
            >
              X:{Math.round(cursor.x)} Y:{Math.round(cursor.y)} · {sampledHex}
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          <span
            className="font-mono-tech rounded px-2 py-0.5 text-[11px] font-medium"
            style={{
              backgroundColor: redactedCount > 0 ? 'var(--ns-green-soft)' : 'var(--ns-accent-soft)',
              color: redactedCount > 0 ? 'var(--ns-green)' : 'var(--ns-accent)',
            }}
          >
            {redactedCount > 0
              ? `I(X;Y) = 0.000 bits · ${redactedCount}/4`
              : lang === 'zh'
                ? '实时交互取景框'
                : 'LIVE INTERACTIVE STAGE'}
          </span>
        </div>
      </div>

      {/* Interactive Canvas Viewport */}
      <div
        className="relative select-none overflow-hidden"
        style={{ cursor: hoverZone ? 'pointer' : 'crosshair', aspectRatio: `${CANVAS_W} / ${CANVAS_H}` }}
        onMouseMove={handlePointerMove}
        onMouseLeave={() => {
          setCursor((c) => ({ ...c, inside: false }));
          setHoverZone(null);
        }}
        onClick={handleClick}
      >
        <canvas
          ref={canvasRef}
          width={CANVAS_W}
          height={CANVAS_H}
          className="block h-full w-full"
        />

        {/* Subtle target hint badges when untouched */}
        {SENSITIVE_ZONES.map((z) => {
          const isHover = hoverZone?.id === z.id;
          const isDone = Boolean(redactedIds[z.id]);
          return (
            <div
              key={z.id}
              className="pointer-events-none absolute transition-all duration-120"
              style={{
                left: `${(z.x / CANVAS_W) * 100}%`,
                top: `${(z.y / CANVAS_H) * 100}%`,
                width: `${(z.w / CANVAS_W) * 100}%`,
                height: `${(z.h / CANVAS_H) * 100}%`,
                border: isHover
                  ? '1.5px solid var(--ns-accent)'
                  : isDone
                    ? '1px dashed rgba(40,184,88,0.55)'
                    : '1px dashed rgba(0,122,255,0.38)',
                borderRadius: '4px',
                backgroundColor: isHover ? 'rgba(0,122,255,0.08)' : 'transparent',
              }}
            >
              {isHover && (
                <div
                  className="font-mono-tech absolute -top-6 left-0 whitespace-nowrap rounded px-1.5 py-0.5 text-[10px] font-semibold text-white shadow-sm"
                  style={{ backgroundColor: 'var(--ns-accent)' }}
                >
                  {lang === 'zh' ? z.labelZh : z.labelEn} · {z.w}×{z.h}
                </div>
              )}
            </div>
          );
        })}

        {/* Full-stage precision crosshair lines */}
        {cursor.inside && (
          <>
            <div
              className="pointer-events-none absolute inset-y-0 w-px"
              style={{
                left: `${(cursor.x / CANVAS_W) * 100}%`,
                backgroundColor: 'rgba(0, 122, 255, 0.45)',
              }}
            />
            <div
              className="pointer-events-none absolute inset-x-0 h-px"
              style={{
                top: `${(cursor.y / CANVAS_H) * 100}%`,
                backgroundColor: 'rgba(0, 122, 255, 0.45)',
              }}
            />
          </>
        )}

        {/* 11x11 Pixel Loupe Magnifier */}
        <div
          className="pointer-events-none absolute z-20 hidden overflow-hidden rounded-lg border shadow-xl transition-opacity duration-100 md:block"
          style={{
            opacity: cursor.inside ? 1 : 0,
            left: `${Math.min(76, Math.max(2, (cursor.x / CANVAS_W) * 100 + (cursor.x > CANVAS_W * 0.72 ? -18 : 2.5)))}%`,
            top: `${Math.min(62, Math.max(4, (cursor.y / CANVAS_H) * 100 + (cursor.y > CANVAS_H * 0.62 ? -34 : 4)))}%`,
            borderColor: 'rgba(255,255,255,0.22)',
            backgroundColor: '#161618',
          }}
        >
          <canvas ref={loupeRef} width={110} height={110} className="block" />
          <div className="font-mono-tech flex items-center justify-between gap-2 bg-[#161618] px-2 py-1 text-[10px] text-neutral-200">
            <span className="flex items-center gap-1">
              <span
                className="inline-block h-2.5 w-2.5 rounded-xs border border-white/25"
                style={{ backgroundColor: sampledHex }}
              />
              {sampledHex}
            </span>
            <span className="text-neutral-400">11×11</span>
          </div>
        </div>

        {/* Toast confirmation */}
        {toast && (
          <div
            className="pointer-events-none absolute bottom-16 left-1/2 z-30 -translate-x-1/2 rounded-full px-3.5 py-1.5 text-xs font-medium text-white shadow-lg"
            style={{ backgroundColor: '#1C1C1E', border: '1px solid rgba(48,209,88,0.45)' }}
          >
            <span style={{ color: '#30D158' }}>✓</span> {toast}
          </div>
        )}

        {/* Authentic NullShot Floating Pill Toolbar */}
        <div
          className="absolute bottom-3 left-1/2 z-20 flex -translate-x-1/2 items-center gap-1 rounded-xl border px-1.5 py-1 shadow-lg backdrop-blur-md"
          style={{
            backgroundColor: isDark ? 'rgba(28,28,31,0.92)' : 'rgba(252,252,254,0.94)',
            borderColor: 'var(--ns-border)',
          }}
          onClick={(e) => e.stopPropagation()}
        >
          {(
            [
              { id: 'fake-mosaic', label: copy.hero.modeFakeMosaic },
              { id: 'smart-erase', label: copy.hero.modeSmartErase },
              { id: 'semantic-mask', label: copy.hero.modeSemantic },
            ] as const
          ).map((item) => {
            const active = mode === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setMode(item.id)}
                className="cursor-pointer whitespace-nowrap rounded-lg px-2.5 py-1 text-xs font-medium transition-colors"
                style={{
                  backgroundColor: active ? 'var(--ns-accent)' : 'transparent',
                  color: active ? '#FFFFFF' : 'var(--ns-ink-secondary)',
                }}
              >
                {item.label}
              </button>
            );
          })}

          <div className="mx-1 h-4 w-px" style={{ backgroundColor: 'var(--ns-border)' }} />

          <button
            type="button"
            onClick={handleAutoScan}
            className="inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-lg px-2.5 py-1 text-xs font-semibold transition-colors"
            style={{
              backgroundColor: 'var(--ns-green-soft)',
              color: 'var(--ns-green)',
            }}
          >
            <Sparkles className="h-3.5 w-3.5" />
            <span>{copy.hero.autoScanBtn}</span>
          </button>

          <button
            type="button"
            onClick={handleReset}
            className="inline-flex cursor-pointer items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium transition-colors"
            style={{ color: 'var(--ns-ink-secondary)' }}
            title={copy.hero.resetStage}
          >
            <RotateCcw className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Bottom caption */}
      <div
        className="border-t px-4 py-2 text-center text-xs"
        style={{
          borderColor: 'var(--ns-border)',
          color: 'var(--ns-ink-secondary)',
          backgroundColor: 'var(--ns-subtle)',
        }}
      >
        {lang === 'zh'
          ? '移动鼠标体验 11×11 像素放大镜与智能吸附，点击任意高亮区域或「一键脱敏」实测零互信息打码'
          : 'Hover for live 11×11 pixel loupe & smart snap — click any highlighted span or Auto Redact to destroy pixels'}
      </div>
    </div>
  );
}

import { useEffect, useRef, useState, useCallback } from 'react';
import { RotateCcw, Sparkles } from 'lucide-react';
import type { Copy, Lang } from '../lib/i18n';
import { applyZeroMiRedaction, type RedactMode } from '../lib/redactEngine';

interface HeroViewfinderProps {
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

const CANVAS_W = 640;
const CANVAS_H = 470;

const SENSITIVE_ZONES: TargetZone[] = [
  { id: 'avatar-nick', labelZh: '头像与昵称', labelEn: 'Avatar & Name', x: 46, y: 86, w: 174, h: 46 },
  { id: 'api-key', labelZh: 'API 密钥', labelEn: 'API Key', x: 168, y: 204, w: 244, h: 28 },
  { id: 'phone', labelZh: '手机号', labelEn: 'Mobile', x: 168, y: 250, w: 174, h: 28 },
  { id: 'db-ip', labelZh: '内网地址', labelEn: 'Internal Host', x: 168, y: 296, w: 196, h: 28 },
];

/**
 * Draws a crisp, authentic macOS desktop capture fragment (real light/dark adaptive window,
 * zero AI chrome, real photographic-style warm desktop backdrop + active NullShot selection frame).
 */
function drawCaptureDesktopScene(ctx: CanvasRenderingContext2D, isDark: boolean) {
  // Subtle natural desk/wallpaper gradient (warm architectural stone / smoked slate — zero neon)
  const bg = ctx.createLinearGradient(0, 0, CANVAS_W, CANVAS_H);
  if (isDark) {
    bg.addColorStop(0, '#1B1C20');
    bg.addColorStop(1, '#121316');
  } else {
    bg.addColorStop(0, '#E8E6E1');
    bg.addColorStop(1, '#D7D5CE');
  }
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, CANVAS_W, CANVAS_H);

  // Main macOS Document / Ops Card
  const cardX = 28;
  const cardY = 26;
  const cardW = 584;
  const cardH = 354;

  ctx.save();
  ctx.shadowColor = isDark ? 'rgba(0,0,0,0.55)' : 'rgba(20,20,22,0.14)';
  ctx.shadowBlur = 32;
  ctx.shadowOffsetY = 14;
  ctx.fillStyle = isDark ? '#18181B' : '#FFFFFF';
  ctx.beginPath();
  ctx.roundRect(cardX, cardY, cardW, cardH, 14);
  ctx.fill();
  ctx.restore();

  ctx.strokeStyle = isDark ? 'rgba(255,255,255,0.08)' : 'rgba(20,20,22,0.08)';
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.roundRect(cardX + 0.5, cardY + 0.5, cardW - 1, cardH - 1, 14);
  ctx.stroke();

  // Window Title Bar
  ctx.fillStyle = isDark ? '#202024' : '#F6F6F4';
  ctx.beginPath();
  ctx.roundRect(cardX, cardY, cardW, 38, [14, 14, 0, 0]);
  ctx.fill();

  const lights = ['#FF5F56', '#FFBD2E', '#27C93F'];
  lights.forEach((col, i) => {
    ctx.fillStyle = col;
    ctx.beginPath();
    ctx.arc(cardX + 20 + i * 16, cardY + 19, 5, 0, Math.PI * 2);
    ctx.fill();
  });

  ctx.fillStyle = isDark ? '#8E8E93' : '#76767B';
  ctx.font = '500 11.5px "JetBrains Mono", monospace';
  ctx.fillText('Ops Handover — #prod-us-west', cardX + 206, cardY + 23);

  // Top Row: Sender Avatar + Name + Timestamp
  const avX = 50;
  const avY = 88;
  ctx.save();
  ctx.beginPath();
  ctx.roundRect(avX, avY, 40, 40, 10);
  ctx.clip();
  ctx.fillStyle = '#D6DFEC';
  ctx.fillRect(avX, avY, 40, 40);
  ctx.fillStyle = '#334E68';
  ctx.beginPath();
  ctx.arc(avX + 20, avY + 40, 16, Math.PI, 0);
  ctx.fill();
  ctx.fillStyle = '#E5B293';
  ctx.beginPath();
  ctx.arc(avX + 20, avY + 16, 8.5, 0, Math.PI * 2);
  ctx.fill();
  ctx.fillStyle = '#1F242D';
  ctx.beginPath();
  ctx.arc(avX + 20, avY + 13, 8.5, Math.PI, 0);
  ctx.fill();
  ctx.restore();

  ctx.fillStyle = isDark ? '#F4F4F6' : '#141416';
  ctx.font = '600 13.5px "Inter", -apple-system, sans-serif';
  ctx.fillText('Lin Wei · SRE', 102, 105);

  ctx.fillStyle = isDark ? '#787880' : '#8A8A90';
  ctx.font = '400 11.5px "Inter", -apple-system, sans-serif';
  ctx.fillText('Rotated primary cluster keys — share redacted copy only.', 102, 125);

  // Divider
  ctx.fillStyle = isDark ? '#27272B' : '#ECECE8';
  ctx.fillRect(cardX + 22, 148, cardW - 44, 1);

  // Embedded Dark Credential Snippet Block
  ctx.fillStyle = isDark ? '#111114' : '#17181C';
  ctx.beginPath();
  ctx.roundRect(48, 166, 544, 188, 10);
  ctx.fill();

  ctx.font = '500 11px "JetBrains Mono", monospace';
  ctx.fillStyle = '#6E7585';
  ctx.fillText('# .env.production', 68, 190);

  const rows = [
    { key: 'API_KEY', val: 'sk-proj-9f8e7d6c5b4a3210', y: 222 },
    { key: 'MOBILE', val: '+86 138-0013-8000', y: 268 },
    { key: 'DB_HOST', val: '10.24.188.42:5432', y: 314 },
  ];

  ctx.font = '400 13px "JetBrains Mono", monospace';
  rows.forEach((r) => {
    ctx.fillStyle = '#6EB0FF';
    ctx.fillText(r.key, 68, r.y);
    ctx.fillStyle = '#5F6676';
    ctx.fillText('=', 142, r.y);
    ctx.fillStyle = '#F3F4F6';
    ctx.fillText(r.val, 170, r.y);
  });

  // Subtle Selection Marquee Frame around the card (actual NullShot look)
  ctx.strokeStyle = '#007AFF';
  ctx.lineWidth = 1.5;
  ctx.strokeRect(cardX - 0.5, cardY - 0.5, cardW + 1, cardH + 1);

  // 8 classic NullShot resize handles on the selection marquee
  const handles: Array<[number, number]> = [
    [cardX, cardY],
    [cardX + cardW / 2, cardY],
    [cardX + cardW, cardY],
    [cardX, cardY + cardH / 2],
    [cardX + cardW, cardY + cardH / 2],
    [cardX, cardY + cardH],
    [cardX + cardW / 2, cardY + cardH],
    [cardX + cardW, cardY + cardH],
  ];
  handles.forEach(([hx, hy]) => {
    ctx.fillStyle = '#FFFFFF';
    ctx.strokeStyle = '#007AFF';
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(hx, hy, 4, 0, Math.PI * 2);
    ctx.fill();
    ctx.stroke();
  });

  // Top-left authentic NullShot size badge (like real macOS overlay)
  ctx.fillStyle = 'rgba(20, 20, 22, 0.88)';
  ctx.beginPath();
  ctx.roundRect(cardX, cardY - 22, 92, 18, 4);
  ctx.fill();
  ctx.fillStyle = '#F4F4F6';
  ctx.font = '500 10px "JetBrains Mono", monospace';
  ctx.fillText('1168 × 708', cardX + 14, cardY - 10);
}

export function HeroViewfinder({ copy, lang, isDark }: HeroViewfinderProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const loupeRef = useRef<HTMLCanvasElement | null>(null);

  const [mode, setMode] = useState<RedactMode>('fake-mosaic');
  const [redactedIds, setRedactedIds] = useState<Record<string, RedactMode>>({
    'api-key': 'fake-mosaic',
  });
  const [cursor, setCursor] = useState<{ x: number; y: number; inside: boolean }>({
    x: 240,
    y: 220,
    inside: false,
  });
  const [hoverZone, setHoverZone] = useState<TargetZone | null>(null);
  const [sampledHex, setSampledHex] = useState<string>('#17181C');
  const [toast, setToast] = useState<string | null>(null);

  const redrawCanvas = useCallback(
    (applied: Record<string, RedactMode>) => {
      const canvas = canvasRef.current;
      if (!canvas) return;
      const ctx = canvas.getContext('2d', { willReadFrequently: true });
      if (!ctx) return;
      drawCaptureDesktopScene(ctx, isDark);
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

    const half = 5;
    const sx = Math.max(0, Math.min(CANVAS_W - 11, Math.round(cx) - half));
    const sy = Math.max(0, Math.min(CANVAS_H - 11, Math.round(cy) - half));
    const patch = sctx.getImageData(sx, sy, 11, 11);

    const cell = 10;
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
    setRedactedIds({
      'avatar-nick': 'fake-mosaic',
      'api-key': mode,
      phone: mode === 'fake-mosaic' ? 'smart-erase' : mode,
      'db-ip': 'semantic-mask',
    });
    setToast(copy.hero.scannedToast);
    window.setTimeout(() => setToast(null), 3200);
  };

  const handleReset = () => {
    setRedactedIds({});
    setToast(null);
  };

  const redactedCount = Object.keys(redactedIds).length;

  return (
    <div className="relative">
      {/* Unboxed Real Capture Stage — Zero Synthetic Header Chrome */}
      <div
        className="relative select-none overflow-hidden rounded-2xl border"
        style={{
          cursor: hoverZone ? 'pointer' : 'crosshair',
          aspectRatio: `${CANVAS_W} / ${CANVAS_H}`,
          borderColor: 'var(--ns-border)',
          boxShadow: 'var(--ns-shadow-stage)',
        }}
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

        {/* Quiet interactive snap targets */}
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
                  ? '1.5px solid #007AFF'
                  : isDone
                    ? '1px solid transparent'
                    : '1px dashed rgba(0, 122, 255, 0.42)',
                borderRadius: '4px',
                backgroundColor: isHover ? 'rgba(0, 122, 255, 0.08)' : 'transparent',
              }}
            >
              {isHover && (
                <div
                  className="font-mono-tech absolute -top-6 left-0 whitespace-nowrap rounded px-1.5 py-0.5 text-[10px] font-medium text-white shadow-sm"
                  style={{ backgroundColor: '#141416' }}
                >
                  {lang === 'zh' ? z.labelZh : z.labelEn}
                </div>
              )}
            </div>
          );
        })}

        {/* Hairline Crosshair */}
        {cursor.inside && (
          <>
            <div
              className="pointer-events-none absolute inset-y-0 w-px"
              style={{
                left: `${(cursor.x / CANVAS_W) * 100}%`,
                backgroundColor: 'rgba(0, 122, 255, 0.35)',
              }}
            />
            <div
              className="pointer-events-none absolute inset-x-0 h-px"
              style={{
                top: `${(cursor.y / CANVAS_H) * 100}%`,
                backgroundColor: 'rgba(0, 122, 255, 0.35)',
              }}
            />
          </>
        )}

        {/* 11x11 Pixel Loupe */}
        <div
          className="pointer-events-none absolute z-20 hidden overflow-hidden rounded-lg border shadow-2xl transition-opacity duration-100 sm:block"
          style={{
            opacity: cursor.inside ? 1 : 0,
            left: `${Math.min(72, Math.max(3, (cursor.x / CANVAS_W) * 100 + (cursor.x > CANVAS_W * 0.66 ? -24 : 3)))}%`,
            top: `${Math.min(62, Math.max(4, (cursor.y / CANVAS_H) * 100 + (cursor.y > CANVAS_H * 0.6 ? -32 : 4)))}%`,
            borderColor: 'rgba(255,255,255,0.2)',
            backgroundColor: '#141416',
          }}
        >
          <canvas ref={loupeRef} width={110} height={110} className="block" />
          <div className="font-mono-tech flex items-center justify-between gap-2 bg-[#141416] px-2 py-1 text-[10px] text-neutral-200">
            <span className="flex items-center gap-1">
              <span
                className="inline-block h-2.5 w-2.5 rounded-xs border border-white/25"
                style={{ backgroundColor: sampledHex }}
              />
              {sampledHex}
            </span>
            <span className="text-neutral-400">
              {Math.round(cursor.x)},{Math.round(cursor.y)}
            </span>
          </div>
        </div>

        {/* Toast */}
        {toast && (
          <div
            className="font-mono-tech pointer-events-none absolute top-4 right-4 z-30 rounded-lg px-3 py-1.5 text-[11px] font-medium text-white shadow-lg"
            style={{ backgroundColor: 'rgba(20,20,22,0.92)' }}
          >
            <span style={{ color: '#30D158' }}>✓</span> {toast}
          </div>
        )}

        {/* Authentic NullShot Floating Pill Toolbar positioned below marquee (just like real macOS app!) */}
        <div
          className="absolute right-4 bottom-3.5 left-4 z-20 flex flex-wrap items-center justify-between gap-1.5 rounded-xl border px-2 py-1.5 shadow-lg backdrop-blur-md"
          style={{
            backgroundColor: isDark ? 'rgba(24,24,27,0.94)' : 'rgba(255,255,255,0.95)',
            borderColor: 'var(--ns-border)',
          }}
          onClick={(e) => e.stopPropagation()}
        >
          <div className="flex items-center gap-0.5">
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
                  className="cursor-pointer whitespace-nowrap rounded-lg px-2.5 py-1 text-[11.5px] font-medium transition-colors"
                  style={{
                    backgroundColor: active ? 'var(--ns-cta-bg)' : 'transparent',
                    color: active ? 'var(--ns-cta-fg)' : 'var(--ns-ink-secondary)',
                  }}
                >
                  {item.label}
                </button>
              );
            })}
          </div>

          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={handleAutoScan}
              className="inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-lg px-2.5 py-1 text-[11.5px] font-semibold text-white transition-opacity hover:opacity-90"
              style={{ backgroundColor: 'var(--ns-accent)' }}
            >
              <Sparkles className="h-3 w-3" />
              <span>{copy.hero.autoScanBtn}</span>
            </button>

            <button
              type="button"
              onClick={handleReset}
              className="inline-flex cursor-pointer items-center rounded-lg p-1.5 transition-colors"
              style={{ color: 'var(--ns-ink-secondary)' }}
              title={copy.hero.resetStage}
            >
              <RotateCcw className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </div>

      {/* Quiet single-line editorial caption underneath */}
      <div className="mt-3 flex items-center justify-between gap-2 px-1 text-[11.5px]">
        <span style={{ color: 'var(--ns-ink-muted)' }}>{copy.hero.stageHint}</span>
        <span
          className="font-mono-tech shrink-0 font-medium"
          style={{ color: redactedCount > 0 ? 'var(--ns-green)' : 'var(--ns-ink-muted)' }}
        >
          I(X;Y) = 0.000 · {redactedCount}/4
        </span>
      </div>
    </div>
  );
}

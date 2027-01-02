import { useEffect, useRef, useState } from 'react';
import { ShieldAlert, ShieldCheck, MoveHorizontal } from 'lucide-react';
import type { Copy, Lang } from '../lib/i18n';
import { applyZeroMiRedaction, type RedactMode } from '../lib/redactEngine';
import { RedactionPlayground } from './RedactionPlayground';

interface RedactionLabProps {
  copy: Copy;
  lang: Lang;
  isDark: boolean;
}

const LAB_W = 860;
const LAB_H = 340;

const SECRET_BOXES = [
  { x: 248, y: 112, w: 320, h: 30, text: 'sk-proj-9f8e7d6c5b4a3210' },
  { x: 248, y: 162, w: 224, h: 30, text: '+86 138-0013-8000' },
  { x: 248, y: 212, w: 256, h: 30, text: 'postgres://10.24.188.42' },
];

function drawTerminalBase(ctx: CanvasRenderingContext2D) {
  ctx.fillStyle = '#14161B';
  ctx.fillRect(0, 0, LAB_W, LAB_H);

  // Subtle top bar
  ctx.fillStyle = '#1D2028';
  ctx.fillRect(0, 0, LAB_W, 42);
  ['#FF5F56', '#FFBD2E', '#27C93F'].forEach((c, i) => {
    ctx.fillStyle = c;
    ctx.beginPath();
    ctx.arc(24 + i * 18, 21, 5.5, 0, Math.PI * 2);
    ctx.fill();
  });

  ctx.fillStyle = '#8C94A6';
  ctx.font = '500 12px "JetBrains Mono", monospace';
  ctx.fillText('secrets.env — Production Cluster (Confidential)', 96, 25);

  ctx.fillStyle = '#626B7E';
  ctx.font = '400 13px "JetBrains Mono", monospace';
  ctx.fillText('# Exported screenshot sample for redaction verification', 44, 82);

  const labels = ['OPENAI_API_KEY', 'ADMIN_MOBILE', 'PRIMARY_DB_URL', 'BUILD_RUNTIME'];
  const ys = [132, 182, 232, 284];
  labels.forEach((lbl, idx) => {
    ctx.fillStyle = '#5BA8FF';
    ctx.fillText(lbl, 44, ys[idx]);
    ctx.fillStyle = '#6B7280';
    ctx.fillText('=', 220, ys[idx]);
  });

  ctx.fillStyle = '#F3F4F6';
  SECRET_BOXES.forEach((b) => {
    ctx.fillText(b.text, b.x + 4, b.y + 20);
  });

  ctx.fillStyle = '#8B93A7';
  ctx.fillText('NullShot core-redact · Rust + Metal', 252, 284);
}

export function RedactionLab({ copy, lang, isDark }: RedactionLabProps) {
  const leftCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const rightCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);

  const [split, setSplit] = useState(50);
  const [dragging, setDragging] = useState(false);
  const [attackOn, setAttackOn] = useState(false);
  const [mode, setMode] = useState<RedactMode>('fake-mosaic');

  // Render Left (Traditional Blur + optional AI Reconstruction)
  useEffect(() => {
    const canvas = leftCanvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    drawTerminalBase(ctx);

    SECRET_BOXES.forEach((b) => {
      ctx.save();
      ctx.beginPath();
      ctx.rect(b.x, b.y, b.w, b.h);
      ctx.clip();

      // Traditional Gaussian blur still retains low-frequency glyph structure
      ctx.fillStyle = '#14161B';
      ctx.fillRect(b.x, b.y, b.w, b.h);

      if (attackOn) {
        // Simulate AI deconvolution/super-resolution recovering readable text
        ctx.filter = 'blur(0.75px) contrast(1.45)';
        ctx.fillStyle = '#FFB454';
        ctx.font = '600 13px "JetBrains Mono", monospace';
        ctx.fillText(b.text, b.x + 4, b.y + 20);
        ctx.filter = 'none';
        ctx.strokeStyle = 'rgba(255, 159, 10, 0.7)';
        ctx.lineWidth = 1.25;
        ctx.strokeRect(b.x + 1, b.y + 1, b.w - 2, b.h - 2);
      } else {
        ctx.filter = 'blur(5.2px)';
        ctx.fillStyle = '#E5E7EB';
        ctx.font = '500 13px "JetBrains Mono", monospace';
        ctx.fillText(b.text, b.x + 4, b.y + 20);
        ctx.filter = 'none';
      }
      ctx.restore();
    });
  }, [attackOn]);

  // Render Right (Real NullShot Zero-MI Redaction — unaffected by AI attack!)
  useEffect(() => {
    const canvas = rightCanvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return;

    drawTerminalBase(ctx);
    SECRET_BOXES.forEach((b, idx) => {
      const m: RedactMode =
        mode === 'fake-mosaic' && idx === 2 ? 'semantic-mask' : mode;
      // Add subtle length-jitter padding (+12..+26px) just like core-redact!
      const jitter = 14 + idx * 8;
      applyZeroMiRedaction(ctx, b.x - 4, b.y - 2, b.w + jitter, b.h + 4, m);
    });

    if (attackOn) {
      // Visual proof badge on right side: AI reconstruction yields 0 signal
      SECRET_BOXES.forEach((b, idx) => {
        const jitter = 14 + idx * 8;
        ctx.strokeStyle = 'rgba(48, 209, 88, 0.65)';
        ctx.lineWidth = 1;
        ctx.strokeRect(b.x - 4, b.y - 2, b.w + jitter, b.h + 4);
      });
    }
  }, [mode, attackOn]);

  const updateSplitFromClientX = (clientX: number) => {
    const el = containerRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pct = ((clientX - rect.left) / rect.width) * 100;
    setSplit(Math.max(8, Math.min(92, pct)));
  };

  useEffect(() => {
    if (!dragging) return;
    const onMove = (e: MouseEvent) => updateSplitFromClientX(e.clientX);
    const onTouch = (e: TouchEvent) => {
      if (e.touches[0]) updateSplitFromClientX(e.touches[0].clientX);
    };
    const onUp = () => setDragging(false);
    window.addEventListener('mousemove', onMove);
    window.addEventListener('touchmove', onTouch, { passive: true });
    window.addEventListener('mouseup', onUp);
    window.addEventListener('touchend', onUp);
    return () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('touchmove', onTouch);
      window.removeEventListener('mouseup', onUp);
      window.removeEventListener('touchend', onUp);
    };
  }, [dragging]);

  return (
    <section
      id="redaction-lab"
      className="border-t py-20 sm:py-28"
      style={{ borderColor: 'var(--ns-border)' }}
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6">
        {/* Header + Controls */}
        <div className="flex flex-col justify-between gap-6 xl:flex-row xl:items-end">
          <div className="max-w-3xl">
            <p
              className="font-mono-tech mb-2.5 text-xs font-semibold tracking-wider uppercase"
              style={{ color: 'var(--ns-accent)' }}
            >
              {copy.redactionLab.eyebrow}
            </p>
            <h2 className="text-2xl font-bold tracking-tight sm:text-[32px] sm:leading-tight">
              {copy.redactionLab.title}
            </h2>
            <p className="mt-3 text-sm leading-relaxed sm:text-[15px]" style={{ color: 'var(--ns-ink-secondary)' }}>
              {copy.redactionLab.subtitle}
            </p>
          </div>

          <div className="flex shrink-0 flex-wrap items-center gap-2.5">
            {/* Mode Switch */}
            <div
              className="flex items-center rounded-lg border p-0.5 text-xs"
              style={{
                borderColor: 'var(--ns-border)',
                backgroundColor: 'var(--ns-subtle)',
              }}
            >
              {(
                [
                  { id: 'fake-mosaic', label: copy.hero.modeFakeMosaic },
                  { id: 'smart-erase', label: copy.hero.modeSmartErase },
                  { id: 'semantic-mask', label: copy.hero.modeSemantic },
                ] as const
              ).map((item) => (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setMode(item.id)}
                  className="cursor-pointer rounded-md px-2.5 py-1.5 font-medium transition-all"
                  style={{
                    backgroundColor: mode === item.id ? 'var(--ns-surface)' : 'transparent',
                    color: mode === item.id ? 'var(--ns-ink)' : 'var(--ns-ink-secondary)',
                    boxShadow: mode === item.id ? 'var(--ns-shadow-sm)' : 'none',
                  }}
                >
                  {item.label}
                </button>
              ))}
            </div>

            {/* AI Super-Res Attack Toggle */}
            <button
              type="button"
              onClick={() => setAttackOn((v) => !v)}
              className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border px-3.5 py-2 text-xs font-semibold transition-all"
              style={{
                borderColor: attackOn ? 'var(--ns-amber)' : 'var(--ns-border)',
                backgroundColor: attackOn ? 'var(--ns-amber-soft)' : 'var(--ns-surface)',
                color: attackOn ? 'var(--ns-amber)' : 'var(--ns-ink)',
              }}
            >
              <ShieldAlert className="h-3.5 w-3.5" />
              <span>{attackOn ? copy.redactionLab.attackActive : copy.redactionLab.attackToggle}</span>
            </button>
          </div>
        </div>

        {/* Split Comparison Stage */}
        <div className="ns-stage-shell mt-8 overflow-hidden rounded-2xl">
          {/* Telemetry Header Bar */}
          <div
            className="grid grid-cols-1 divide-y border-b text-xs sm:grid-cols-2 sm:divide-x sm:divide-y-0"
            style={{
              borderColor: 'var(--ns-border)',
              backgroundColor: 'var(--ns-subtle)',
            }}
          >
            <div className="flex items-center justify-between gap-2 px-4 py-2.5">
              <span className="inline-flex items-center gap-1.5 font-semibold" style={{ color: 'var(--ns-amber)' }}>
                <ShieldAlert className="h-3.5 w-3.5" />
                {copy.redactionLab.leftBadge}
              </span>
              <span className="font-mono-tech text-[11px]" style={{ color: 'var(--ns-ink-secondary)' }}>
                {copy.redactionLab.leftMetric}
              </span>
            </div>
            <div
              className="flex items-center justify-between gap-2 px-4 py-2.5"
              style={{ borderColor: 'var(--ns-border)' }}
            >
              <span className="inline-flex items-center gap-1.5 font-semibold" style={{ color: 'var(--ns-green)' }}>
                <ShieldCheck className="h-3.5 w-3.5" />
                {copy.redactionLab.rightBadge}
              </span>
              <span className="font-mono-tech text-[11px]" style={{ color: 'var(--ns-green)' }}>
                {copy.redactionLab.rightMetric}
              </span>
            </div>
          </div>

          {/* Interactive Draggable Comparison Viewport */}
          <div
            ref={containerRef}
            className="relative select-none overflow-hidden bg-[#14161B]"
            style={{ aspectRatio: `${LAB_W} / ${LAB_H}`, cursor: 'ew-resize' }}
            onMouseDown={(e) => {
              setDragging(true);
              updateSplitFromClientX(e.clientX);
            }}
            onTouchStart={(e) => {
              setDragging(true);
              if (e.touches[0]) updateSplitFromClientX(e.touches[0].clientX);
            }}
          >
            {/* Right Base Layer: NullShot */}
            <canvas
              ref={rightCanvasRef}
              width={LAB_W}
              height={LAB_H}
              className="block h-full w-full"
            />

            {/* Left Clipped Layer: Traditional Blur */}
            <div
              className="pointer-events-none absolute inset-0"
              style={{ clipPath: `inset(0 ${100 - split}% 0 0)` }}
            >
              <canvas
                ref={leftCanvasRef}
                width={LAB_W}
                height={LAB_H}
                className="block h-full w-full"
              />
            </div>

            {/* Attack Result Callouts */}
            {attackOn && (
              <>
                <div
                  className="font-mono-tech pointer-events-none absolute bottom-3 left-3 max-w-[44%] rounded-md border px-2.5 py-1.5 text-[11px] font-medium"
                  style={{
                    backgroundColor: 'rgba(20, 22, 27, 0.9)',
                    borderColor: 'rgba(255, 159, 10, 0.5)',
                    color: '#FF9F0A',
                  }}
                >
                  {copy.redactionLab.attackWarnLeft}
                </div>
                <div
                  className="font-mono-tech pointer-events-none absolute right-3 bottom-3 max-w-[44%] rounded-md border px-2.5 py-1.5 text-[11px] font-medium"
                  style={{
                    backgroundColor: 'rgba(20, 22, 27, 0.9)',
                    borderColor: 'rgba(48, 209, 88, 0.5)',
                    color: '#30D158',
                  }}
                >
                  {copy.redactionLab.attackSafeRight}
                </div>
              </>
            )}

            {/* Draggable Vertical Handle */}
            <div
              className="pointer-events-none absolute inset-y-0 z-10 w-0.5 bg-white/90 shadow-lg"
              style={{ left: `${split}%` }}
            >
              <div
                className="absolute top-1/2 left-1/2 flex h-9 w-9 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full border bg-[#1C1C1E] text-white shadow-xl"
                style={{ borderColor: 'rgba(255,255,255,0.28)' }}
              >
                <MoveHorizontal className="h-4 w-4" />
              </div>
            </div>
          </div>

          {/* EXIF / Metadata Footer Diff */}
          <div
            className="font-mono-tech grid grid-cols-1 divide-y border-t text-[11px] sm:grid-cols-2 sm:divide-x sm:divide-y-0"
            style={{
              borderColor: 'var(--ns-border)',
              backgroundColor: 'var(--ns-subtle)',
            }}
          >
            <div className="px-4 py-2.5" style={{ color: 'var(--ns-ink-secondary)' }}>
              {copy.redactionLab.leftExif}
            </div>
            <div
              className="px-4 py-2.5 font-medium"
              style={{ color: 'var(--ns-green)', borderColor: 'var(--ns-border)' }}
            >
              {copy.redactionLab.rightExif}
            </div>
          </div>
        </div>

        {/* Interactive Click-to-Redact & 11x11 Loupe Playground */}
        <div className="mt-8">
          <div className="mb-3 flex flex-wrap items-baseline justify-between gap-2">
            <h3 className="text-lg font-bold tracking-tight">
              {lang === 'zh' ? '亲手试打码 · 实时取景框与 11×11 像素放大镜' : 'Try Redacting Live · Viewfinder & 11×11 Pixel Loupe'}
            </h3>
            <span className="font-mono-tech text-[11px]" style={{ color: 'var(--ns-ink-muted)' }}>
              {lang === 'zh' ? '支持伪马赛克 / 无痕擦除 / 斜纹遮挡 / 一键脱敏' : 'FakeMosaic · SmartErase · SemanticMask · Auto Scan'}
            </span>
          </div>
          <RedactionPlayground copy={copy} lang={lang} isDark={isDark} />
        </div>

        {/* 3 Engineering Proofs */}
        <div className="mt-6 grid gap-4 md:grid-cols-3">
          {copy.redactionLab.proofs.map((p, idx) => (
            <div key={p.title} className="ns-card rounded-xl p-5">
              <div
                className="font-mono-tech text-[11px] font-semibold"
                style={{ color: 'var(--ns-ink-muted)' }}
              >
                0{idx + 1} / CORE-REDACT
              </div>
              <h3 className="mt-2 text-[15px] font-semibold">{p.title}</h3>
              <p className="mt-1.5 text-xs leading-relaxed" style={{ color: 'var(--ns-ink-secondary)' }}>
                {p.desc}
              </p>
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}

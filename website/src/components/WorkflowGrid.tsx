import { useState } from 'react';
import { Eye, Film, MousePointerClick, ScanText, ScrollText } from 'lucide-react';
import type { Copy, Lang } from '../lib/i18n';

interface WorkflowGridProps {
  copy: Copy;
  lang: Lang;
}

export function WorkflowGrid({ copy, lang }: WorkflowGridProps) {
  const [trimIn, setTrimIn] = useState(14);
  const [trimOut, setTrimOut] = useState(84);
  const [pinOpacity, setPinOpacity] = useState(88);
  const [clickThrough, setClickThrough] = useState(false);

  const icons = [ScrollText, Film, MousePointerClick, ScanText];

  return (
    <section
      id="workflow"
      className="border-t py-20 sm:py-28"
      style={{ borderColor: 'var(--ns-border)' }}
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6">
        <div className="max-w-3xl">
          <p
            className="font-mono-tech mb-2.5 text-xs font-semibold tracking-wider uppercase"
            style={{ color: 'var(--ns-accent)' }}
          >
            {copy.workflow.eyebrow}
          </p>
          <h2 className="text-2xl font-bold tracking-tight sm:text-[32px] sm:leading-tight">
            {copy.workflow.title}
          </h2>
          <p className="mt-3 text-sm leading-relaxed sm:text-[15px]" style={{ color: 'var(--ns-ink-secondary)' }}>
            {copy.workflow.subtitle}
          </p>
        </div>

        {/* 2x2 Swiss Architectural Grid with Real Mini-Interactive Widgets */}
        <div className="mt-10 grid gap-5 md:grid-cols-2">
          {copy.workflow.cards.map((card, idx) => {
            const Icon = icons[idx];
            return (
              <div
                key={card.tag}
                className="ns-card flex flex-col justify-between rounded-2xl p-6"
              >
                <div>
                  <div className="flex items-center justify-between gap-2">
                    <span
                      className="font-mono-tech inline-flex items-center gap-1.5 text-[11px] font-semibold"
                      style={{ color: 'var(--ns-accent)' }}
                    >
                      <Icon className="h-3.5 w-3.5" />
                      {card.tag}
                    </span>
                    <span
                      className="font-mono-tech rounded-md border px-2 py-0.5 text-[11px]"
                      style={{
                        borderColor: 'var(--ns-border)',
                        backgroundColor: 'var(--ns-subtle)',
                        color: 'var(--ns-ink-secondary)',
                      }}
                    >
                      {card.stat}
                    </span>
                  </div>

                  <h3 className="mt-3 text-lg font-bold tracking-tight">{card.title}</h3>
                  <p className="mt-2 text-sm leading-relaxed" style={{ color: 'var(--ns-ink-secondary)' }}>
                    {card.desc}
                  </p>
                </div>

                {/* Purposeful Hardware-Style Interactive Preview per Card */}
                <div
                  className="mt-5 rounded-xl border p-3.5"
                  style={{ borderColor: 'var(--ns-border)', backgroundColor: 'var(--ns-subtle)' }}
                >
                  {idx === 0 && (
                    /* Scroll HUD direct-copy bar replica */
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="font-mono-tech flex items-center gap-2 text-[11px]">
                        <span className="h-2 w-2 rounded-full" style={{ backgroundColor: 'var(--ns-green)' }} />
                        <span>1440 × 6820 px · 9 frames</span>
                      </div>
                      <div className="flex items-center gap-1.5 text-[11px] font-medium">
                        <span
                          className="rounded-md border px-2 py-1"
                          style={{ borderColor: 'var(--ns-border)', backgroundColor: 'var(--ns-surface)' }}
                        >
                          {lang === 'zh' ? '编辑' : 'Edit'}
                        </span>
                        <span
                          className="rounded-md px-2.5 py-1 font-semibold text-white"
                          style={{ backgroundColor: 'var(--ns-accent)' }}
                        >
                          {lang === 'zh' ? '直接复制 ↵' : 'Copy ↵'}
                        </span>
                      </div>
                    </div>
                  )}

                  {idx === 1 && (
                    /* Live interactive video trim timeline replica */
                    <div className="space-y-2">
                      <div className="font-mono-tech flex items-center justify-between text-[11px]">
                        <span style={{ color: 'var(--ns-ink-secondary)' }}>
                          IN 00:{String(Math.round(trimIn * 0.12)).padStart(2, '0')}.0
                        </span>
                        <span className="font-semibold" style={{ color: 'var(--ns-accent)' }}>
                          KEEP {((trimOut - trimIn) * 0.12).toFixed(1)}s
                        </span>
                        <span style={{ color: 'var(--ns-ink-secondary)' }}>
                          OUT 00:{String(Math.round(trimOut * 0.12)).padStart(2, '0')}.0
                        </span>
                      </div>
                      <div className="relative h-7 overflow-hidden rounded-md border" style={{ borderColor: 'var(--ns-border)', backgroundColor: 'var(--ns-surface)' }}>
                        <div
                          className="absolute inset-y-0 border-x-2"
                          style={{
                            left: `${trimIn}%`,
                            right: `${100 - trimOut}%`,
                            borderColor: 'var(--ns-accent)',
                            backgroundColor: 'var(--ns-accent-soft)',
                          }}
                        />
                      </div>
                      <div className="grid grid-cols-2 gap-3">
                        <input
                          type="range"
                          min={0}
                          max={trimOut - 15}
                          value={trimIn}
                          onChange={(e) => setTrimIn(Number(e.target.value))}
                          className="ns-slider w-full"
                          aria-label="Trim start"
                        />
                        <input
                          type="range"
                          min={trimIn + 15}
                          max={100}
                          value={trimOut}
                          onChange={(e) => setTrimOut(Number(e.target.value))}
                          className="ns-slider w-full"
                          aria-label="Trim end"
                        />
                      </div>
                    </div>
                  )}

                  {idx === 2 && (
                    /* Interactive Pin opacity + click-through preview */
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div className="flex items-center gap-2.5">
                        <Eye className="h-3.5 w-3.5" style={{ color: 'var(--ns-ink-secondary)' }} />
                        <input
                          type="range"
                          min={35}
                          max={100}
                          value={pinOpacity}
                          onChange={(e) => setPinOpacity(Number(e.target.value))}
                          className="ns-slider w-24"
                          aria-label="Pin opacity"
                        />
                        <span className="font-mono-tech text-[11px]" style={{ color: 'var(--ns-ink-secondary)' }}>
                          {pinOpacity}%
                        </span>
                      </div>
                      <button
                        type="button"
                        onClick={() => setClickThrough((v) => !v)}
                        className="font-mono-tech cursor-pointer rounded-md border px-2.5 py-1 text-[11px] font-semibold transition-colors"
                        style={{
                          borderColor: clickThrough ? 'var(--ns-accent)' : 'var(--ns-border)',
                          backgroundColor: clickThrough ? 'var(--ns-accent-soft)' : 'var(--ns-surface)',
                          color: clickThrough ? 'var(--ns-accent)' : 'var(--ns-ink-secondary)',
                        }}
                      >
                        {clickThrough
                          ? lang === 'zh'
                            ? '鼠标穿透: 开'
                            : 'Click-Through: ON'
                          : lang === 'zh'
                            ? '鼠标穿透: 关'
                            : 'Click-Through: OFF'}
                      </button>
                    </div>
                  )}

                  {idx === 3 && (
                    /* Real offline OCR readout */
                    <div className="font-mono-tech flex items-center justify-between gap-2 text-[11px]">
                      <span className="truncate" style={{ color: 'var(--ns-ink-secondary)' }}>
                        VNRecognizeTextRequest · 38ms · 100% On-Device
                      </span>
                      <span
                        className="shrink-0 rounded px-2 py-0.5 font-semibold"
                        style={{ backgroundColor: 'var(--ns-green-soft)', color: 'var(--ns-green)' }}
                      >
                        0 KB NET
                      </span>
                    </div>
                  )}
                </div>
              </div>
            );
          })}
        </div>

        {/* Authentic Real-Capture Showcase Strip (using real repo screenshots!) */}
        <div className="mt-8 grid gap-5 lg:grid-cols-2">
          <figure className="ns-card overflow-hidden rounded-2xl">
            <img
              src="/images/anti-ai-redaction.png"
              alt="NullShot Anti-AI Redaction real output"
              className="block w-full object-cover"
              loading="lazy"
            />
            <figcaption
              className="font-mono-tech border-t px-4 py-2.5 text-[11px]"
              style={{ borderColor: 'var(--ns-border)', color: 'var(--ns-ink-secondary)' }}
            >
              {lang === 'zh'
                ? '实机导出样本 · 伪马赛克 / 无痕擦除 / 语义斜纹对比'
                : 'ACTUAL OUTPUT · FakeMosaic / SmartErase / SemanticMask'}
            </figcaption>
          </figure>
          <figure className="ns-card overflow-hidden rounded-2xl">
            <img
              src="/images/beautify-and-watermark.png"
              alt="NullShot Beautifier and Anti-AI Watermark real output"
              className="block w-full object-cover"
              loading="lazy"
            />
            <figcaption
              className="font-mono-tech border-t px-4 py-2.5 text-[11px]"
              style={{ borderColor: 'var(--ns-border)', color: 'var(--ns-ink-secondary)' }}
            >
              {lang === 'zh'
                ? '实机导出样本 · 美化外壳、正片叠底荧光笔与自适应反色抗 AI 水印'
                : 'ACTUAL OUTPUT · Beautifier Frame, Highlighter & Adaptive Anti-AI Watermark'}
            </figcaption>
          </figure>
        </div>
      </div>
    </section>
  );
}

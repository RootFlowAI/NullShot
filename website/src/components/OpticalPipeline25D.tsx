import { useEffect, useRef, useState } from 'react';
import { Layers } from 'lucide-react';
import type { Copy } from '../lib/i18n';

interface OpticalPipeline25DProps {
  copy: Copy;
  isDark: boolean;
}

export function OpticalPipeline25D({ copy, isDark }: OpticalPipeline25DProps) {
  const sectionRef = useRef<HTMLElement | null>(null);
  const [explode, setExplode] = useState(0.78);
  const [manualOverride, setManualOverride] = useState(false);
  const [activeLayer, setActiveLayer] = useState<number | null>(null);

  // Scroll-driven 2.5D optical expansion (stops overriding once user manually scrubs slider)
  useEffect(() => {
    if (manualOverride) return;
    let raf = 0;
    const update = () => {
      const el = sectionRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const vh = window.innerHeight || 900;
      // Map section entering viewport -> centered into [0.08, 1.0]
      const raw = (vh * 0.85 - rect.top) / (vh * 0.72);
      const clamped = Math.max(0.06, Math.min(1, raw));
      setExplode(clamped);
    };
    const onScroll = () => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(update);
    };
    update();
    window.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('resize', onScroll, { passive: true });
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener('scroll', onScroll);
      window.removeEventListener('resize', onScroll);
    };
  }, [manualOverride]);

  const rotX = explode * 50;
  const rotZ = -explode * 24;
  const gapZ = explode * 54;

  const layerOpacity = (idx: number) => {
    if (activeLayer === null) return 1;
    return activeLayer === idx ? 1 : 0.22;
  };

  return (
    <section
      id="pipeline"
      ref={sectionRef}
      className="border-t py-20 sm:py-28"
      style={{ borderColor: 'var(--ns-border)' }}
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6">
        {/* Section Header */}
        <div className="flex flex-col justify-between gap-6 lg:flex-row lg:items-end">
          <div className="max-w-2xl">
            <p
              className="font-mono-tech mb-2.5 text-xs font-semibold tracking-wider uppercase"
              style={{ color: 'var(--ns-accent)' }}
            >
              {copy.pipeline.eyebrow}
            </p>
            <h2 className="text-2xl font-bold tracking-tight sm:text-[32px] sm:leading-tight">
              {copy.pipeline.title}
            </h2>
            <p className="mt-3 text-sm leading-relaxed sm:text-[15px]" style={{ color: 'var(--ns-ink-secondary)' }}>
              {copy.pipeline.subtitle}
            </p>
          </div>

          {/* Optical Depth Scrub Control */}
          <div
            className="ns-card flex items-center gap-3 rounded-xl px-4 py-2.5"
            style={{ minWidth: '286px' }}
          >
            <Layers className="h-4 w-4 shrink-0" style={{ color: 'var(--ns-accent)' }} />
            <div className="flex-1">
              <div className="font-mono-tech mb-1 flex items-center justify-between gap-4 text-[11px]">
                <span className="whitespace-nowrap" style={{ color: 'var(--ns-ink-secondary)' }}>
                  {copy.pipeline.depthLabel}
                </span>
                <span className="whitespace-nowrap font-semibold">
                  {explode > 0.5 ? copy.pipeline.exploded : copy.pipeline.stacked} ({Math.round(explode * 100)}%)
                </span>
              </div>
              <input
                type="range"
                min={0}
                max={100}
                value={Math.round(explode * 100)}
                onChange={(e) => {
                  setManualOverride(true);
                  setExplode(Number(e.target.value) / 100);
                }}
                className="ns-slider w-full"
                aria-label={copy.pipeline.depthLabel}
              />
            </div>
          </div>
        </div>

        {/* Main 2.5D Dissection Grid */}
        <div className="mt-10 grid items-center gap-8 lg:grid-cols-12">
          {/* Left: 2.5D Multi-Plane Optical Stage */}
          <div
            className="ns-stage-shell ns-drafting-grid ns-perspective-viewport relative flex min-h-[420px] items-center justify-center overflow-hidden rounded-2xl p-6 sm:min-h-[490px] lg:col-span-7"
          >
            {/* Corner calibration ticks */}
            <div
              className="font-mono-tech pointer-events-none absolute top-3.5 left-4 text-[10px]"
              style={{ color: 'var(--ns-ink-muted)' }}
            >
              PITCH {rotX.toFixed(0)}° · YAW {rotZ.toFixed(0)}° · ΔZ {gapZ.toFixed(0)}px
            </div>
            <div
              className="font-mono-tech pointer-events-none absolute right-4 bottom-3.5 text-[10px]"
              style={{ color: 'var(--ns-ink-muted)' }}
            >
              4 OPTICAL PLANES · ALPHA SEPARATED
            </div>

            {/* 3D Plane Stack */}
            <div
              className="ns-preserve-3d relative h-[210px] w-[300px] sm:h-[245px] sm:w-[370px]"
              style={{
                transform: `translateY(${explode * 18}px) rotateX(${rotX}deg) rotateZ(${rotZ}deg)`,
                transition: manualOverride ? 'transform 120ms ease-out' : 'transform 90ms linear',
              }}
            >
              {/* LAYER 00: Raw GPU Framebuffer */}
              <div
                onMouseEnter={() => setActiveLayer(0)}
                onMouseLeave={() => setActiveLayer(null)}
                className="absolute inset-0 cursor-pointer rounded-xl border p-4 transition-opacity duration-200"
                style={{
                  transform: `translateZ(${-gapZ * 1.5}px)`,
                  opacity: layerOpacity(0),
                  backgroundColor: isDark ? '#181A20' : '#FFFFFF',
                  borderColor: activeLayer === 0 ? 'var(--ns-accent)' : 'var(--ns-border)',
                  boxShadow: isDark
                    ? '0 24px 48px rgba(0,0,0,0.55)'
                    : '0 20px 44px rgba(15,23,42,0.12)',
                }}
              >
                <div className="flex items-center justify-between">
                  <div className="flex gap-1.5">
                    <span className="h-2.5 w-2.5 rounded-full bg-[#FF5F56]" />
                    <span className="h-2.5 w-2.5 rounded-full bg-[#FFBD2E]" />
                    <span className="h-2.5 w-2.5 rounded-full bg-[#27C93F]" />
                  </div>
                  <span className="font-mono-tech text-[10px]" style={{ color: 'var(--ns-ink-muted)' }}>
                    60Hz BGRA
                  </span>
                </div>
                <div className="font-mono-tech mt-5 space-y-2.5 text-[11px] sm:text-xs">
                  <div className="flex items-center gap-2">
                    <span style={{ color: 'var(--ns-accent)' }}>API_KEY</span>
                    <span style={{ color: 'var(--ns-ink-muted)' }}>=</span>
                    <span className="font-semibold">sk-proj-9f8e7d6c5b</span>
                  </div>
                  <div className="flex items-center gap-2">
                    <span style={{ color: 'var(--ns-accent)' }}>MOBILE</span>
                    <span style={{ color: 'var(--ns-ink-muted)' }}>=</span>
                    <span className="font-semibold">+86 138-0013-8000</span>
                  </div>
                  <div className="flex items-center gap-2">
                    <span style={{ color: 'var(--ns-accent)' }}>DB_HOST</span>
                    <span style={{ color: 'var(--ns-ink-muted)' }}>=</span>
                    <span className="font-semibold">10.24.188.42:5432</span>
                  </div>
                  <div className="pt-2 text-[10px] font-semibold" style={{ color: 'var(--ns-ink-secondary)' }}>
                    L0 · RAW FRAMEBUFFER
                  </div>
                </div>
              </div>

              {/* LAYER 01: ChaCha20 Zero-MI Redaction Mask (Transparent Alpha Plane!) */}
              <div
                onMouseEnter={() => setActiveLayer(1)}
                onMouseLeave={() => setActiveLayer(null)}
                className="absolute inset-0 cursor-pointer rounded-xl border p-4 transition-opacity duration-200"
                style={{
                  transform: `translateZ(${-gapZ * 0.5}px)`,
                  opacity: layerOpacity(1),
                  backgroundColor: isDark ? 'rgba(20, 22, 27, 0.34)' : 'rgba(255, 255, 255, 0.38)',
                  backdropFilter: 'blur(1px)',
                  borderColor: activeLayer === 1 ? 'var(--ns-accent)' : 'rgba(0, 122, 255, 0.4)',
                }}
              >
                <div className="flex justify-start">
                  <span
                    className="font-mono-tech rounded px-1.5 py-0.5 text-[9.5px] font-semibold"
                    style={{ backgroundColor: 'var(--ns-accent-soft)', color: 'var(--ns-accent)' }}
                  >
                    L1 · CORE-REDACT (ALPHA)
                  </span>
                </div>
                {/* Pixel-aligned opaque ChaCha20 redaction blocks */}
                <div className="mt-5 space-y-2.5 pl-[78px] sm:pl-[86px]">
                  <div
                    className="h-5 w-40 rounded-xs border border-white/15"
                    style={{
                      backgroundImage:
                        'repeating-linear-gradient(90deg, #2d3440 0 10px, #1f242d 10px 20px, #3b4252 20px 30px, #252b36 30px 40px)',
                    }}
                  />
                  <div
                    className="h-5 w-36 rounded-xs border border-dashed"
                    style={{
                      borderColor: 'var(--ns-green)',
                      backgroundColor: isDark ? '#181A20' : '#F4F5F7',
                    }}
                  />
                  <div
                    className="h-5 w-38 rounded-xs border border-white/20"
                    style={{
                      backgroundImage:
                        'repeating-linear-gradient(-45deg, #232730 0 5px, #353c4a 5px 10px)',
                    }}
                  />
                </div>
                <div
                  className="font-mono-tech absolute bottom-3 left-4 text-[10px] font-semibold"
                  style={{ color: 'var(--ns-green)' }}
                >
                  I(X;Y) = 0.000 bits
                </div>
              </div>

              {/* LAYER 02: 2D-DCT Blind Watermark Frequency Matrix (Transparent Alpha Plane!) */}
              <div
                onMouseEnter={() => setActiveLayer(2)}
                onMouseLeave={() => setActiveLayer(null)}
                className="absolute inset-0 cursor-pointer overflow-hidden rounded-xl border p-4 transition-opacity duration-200"
                style={{
                  transform: `translateZ(${gapZ * 0.55}px)`,
                  opacity: layerOpacity(2),
                  backgroundColor: isDark ? 'rgba(10, 132, 255, 0.06)' : 'rgba(0, 122, 255, 0.05)',
                  borderColor: activeLayer === 2 ? 'var(--ns-green)' : 'rgba(40, 184, 88, 0.5)',
                  backgroundImage:
                    'linear-gradient(to right, rgba(40,184,88,0.18) 1px, transparent 1px), linear-gradient(to bottom, rgba(40,184,88,0.18) 1px, transparent 1px)',
                  backgroundSize: '26px 26px',
                }}
              >
                <div className="font-mono-tech absolute right-3 bottom-3">
                  <span
                    className="rounded px-1.5 py-0.5 text-[9.5px] font-semibold"
                    style={{ backgroundColor: 'var(--ns-green-soft)', color: 'var(--ns-green)' }}
                  >
                    L2 · 2D-DCT 128×128
                  </span>
                </div>
                {/* Subtle diagonal visible watermark + frequency pair annotation */}
                <div
                  className="font-mono-tech pointer-events-none flex h-full items-center justify-center text-xs font-semibold tracking-[0.22em] uppercase"
                  style={{
                    transform: 'rotate(-18deg) translateY(-10px)',
                    color: isDark ? 'rgba(48,209,88,0.42)' : 'rgba(22,138,68,0.45)',
                  }}
                >
                  C(2,3) − C(3,2) · CRC16 · KEYED
                </div>
              </div>

              {/* LAYER 03: Clean Export Stream & Viewfinder Brackets */}
              <div
                onMouseEnter={() => setActiveLayer(3)}
                onMouseLeave={() => setActiveLayer(null)}
                className="absolute inset-0 cursor-pointer rounded-xl border-2 p-3 transition-opacity duration-200"
                style={{
                  transform: `translateZ(${gapZ * 1.55}px)`,
                  opacity: layerOpacity(3),
                  borderColor: 'var(--ns-accent)',
                  backgroundColor: isDark ? 'rgba(255,255,255,0.025)' : 'rgba(255,255,255,0.16)',
                  boxShadow: '0 0 0 1px rgba(0,122,255,0.18) inset',
                }}
              >
                {/* Optical corner brackets */}
                <span className="absolute -top-1 -left-1 h-4 w-4 border-t-3 border-l-3" style={{ borderColor: 'var(--ns-accent)' }} />
                <span className="absolute -top-1 -right-1 h-4 w-4 border-t-3 border-r-3" style={{ borderColor: 'var(--ns-accent)' }} />
                <span className="absolute -bottom-1 -left-1 h-4 w-4 border-b-3 border-l-3" style={{ borderColor: 'var(--ns-accent)' }} />
                <span className="absolute -bottom-1 -right-1 h-4 w-4 border-b-3 border-r-3" style={{ borderColor: 'var(--ns-accent)' }} />

                <div className="flex items-center justify-between">
                  <span
                    className="font-mono-tech rounded px-1.5 py-0.5 text-[9.5px] font-semibold text-white"
                    style={{ backgroundColor: 'var(--ns-accent)' }}
                  >
                    L3 · CLEAN PNG / MP4
                  </span>
                  <span
                    className="font-mono-tech rounded px-1.5 py-0.5 text-[9.5px] font-semibold"
                    style={{
                      backgroundColor: isDark ? 'rgba(22,22,24,0.86)' : 'rgba(255,255,255,0.9)',
                      color: 'var(--ns-ink)',
                    }}
                  >
                    EXIF: 0 B
                  </span>
                </div>

                {/* Mini floating NullShot pill */}
                <div
                  className="font-mono-tech absolute right-3 bottom-3 flex items-center gap-2 rounded-lg border px-2.5 py-1 text-[10px] font-medium shadow-md"
                  style={{
                    backgroundColor: isDark ? 'rgba(24,24,27,0.92)' : 'rgba(255,255,255,0.94)',
                    borderColor: 'var(--ns-border)',
                  }}
                >
                  <span style={{ color: 'var(--ns-green)' }}>●</span>
                  <span>Zero Trace</span>
                  <span
                    className="rounded px-1.5 py-0.5 text-[9px] text-white"
                    style={{ backgroundColor: 'var(--ns-accent)' }}
                  >
                    ⌘C
                  </span>
                </div>
              </div>
            </div>
          </div>

          {/* Right: Synchronized 4-Plane Spec Cards */}
          <div className="space-y-3 lg:col-span-5">
            {copy.pipeline.layers.map((layer, idx) => {
              const focused = activeLayer === idx;
              return (
                <button
                  key={layer.id}
                  type="button"
                  onMouseEnter={() => setActiveLayer(idx)}
                  onMouseLeave={() => setActiveLayer(null)}
                  onClick={() => {
                    setManualOverride(true);
                    setExplode(0.95);
                    setActiveLayer((prev) => (prev === idx ? null : idx));
                  }}
                  className="ns-card block w-full cursor-pointer rounded-xl p-4 text-left transition-all"
                  style={{
                    borderColor: focused ? 'var(--ns-accent)' : 'var(--ns-border)',
                    transform: focused ? 'translateX(4px)' : 'none',
                  }}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span
                      className="font-mono-tech text-[11px] font-semibold"
                      style={{ color: focused ? 'var(--ns-accent)' : 'var(--ns-ink-muted)' }}
                    >
                      {layer.code}
                    </span>
                    <span
                      className="font-mono-tech rounded px-2 py-0.5 text-[11px] font-medium"
                      style={{
                        backgroundColor: 'var(--ns-subtle)',
                        color: 'var(--ns-ink-secondary)',
                      }}
                    >
                      {layer.metric}
                    </span>
                  </div>
                  <h3 className="mt-1.5 text-[15px] font-semibold">{layer.title}</h3>
                  <p className="mt-1 text-xs leading-relaxed" style={{ color: 'var(--ns-ink-secondary)' }}>
                    {layer.desc}
                  </p>
                </button>
              );
            })}
          </div>
        </div>
      </div>
    </section>
  );
}

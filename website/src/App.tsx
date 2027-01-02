import { useEffect, useState } from 'react';
import { ArrowDown, ArrowUpRight, Check, Download, Github, Shield } from 'lucide-react';
import { COPY, type Lang } from './lib/i18n';
import {
  detectOS,
  FALLBACK_RELEASE,
  fetchLatestRelease,
  GITHUB_REPO,
  type ReleaseInfo,
} from './lib/release';
import { Navbar, type ThemePref } from './components/Navbar';
import { OpticalPipeline25D } from './components/OpticalPipeline25D';
import { RedactionLab } from './components/RedactionLab';
import { WatermarkLab } from './components/WatermarkLab';
import { WorkflowGrid } from './components/WorkflowGrid';

function getInitialLang(): Lang {
  if (typeof window === 'undefined') return 'zh';
  const saved = localStorage.getItem('nullshot-lang');
  if (saved === 'zh' || saved === 'en') return saved;
  return navigator.language.toLowerCase().startsWith('zh') ? 'zh' : 'en';
}

function getInitialThemePref(): ThemePref {
  if (typeof window === 'undefined') return 'system';
  const saved = localStorage.getItem('nullshot-theme');
  if (saved === 'light' || saved === 'dark' || saved === 'system') return saved;
  return 'system';
}

export function App() {
  const [lang, setLang] = useState<Lang>(getInitialLang);
  const [themePref, setThemePref] = useState<ThemePref>(getInitialThemePref);
  const [systemDark, setSystemDark] = useState<boolean>(() =>
    typeof window !== 'undefined'
      ? window.matchMedia('(prefers-color-scheme: dark)').matches
      : false
  );
  const [release, setRelease] = useState<ReleaseInfo>(FALLBACK_RELEASE);
  const [visitorOS] = useState(() => detectOS());
  const [heroParallax, setHeroParallax] = useState<{ x: number; y: number; px: number; py: number }>({
    x: 0,
    y: 0,
    px: 0,
    py: 0,
  });

  const isDark = themePref === 'dark' || (themePref === 'system' && systemDark);
  const copy = COPY[lang];

  // Follow macOS / Windows system appearance changes in real time
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const handler = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    setSystemDark(mq.matches);
    mq.addEventListener('change', handler);
    return () => mq.removeEventListener('change', handler);
  }, []);

  useEffect(() => {
    document.documentElement.classList.toggle('dark', isDark);
    document.documentElement.dataset.themePref = themePref;
    try {
      localStorage.setItem('nullshot-theme', themePref);
    } catch {
      // ignore storage restrictions
    }
  }, [isDark, themePref]);

  useEffect(() => {
    document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en';
    try {
      localStorage.setItem('nullshot-lang', lang);
    } catch {
      // ignore
    }
  }, [lang]);

  useEffect(() => {
    fetchLatestRelease().then(setRelease);
  }, []);

  const primaryUrl = visitorOS === 'windows' ? release.winUrl : release.macUrl;
  const primaryLabel =
    visitorOS === 'windows' ? copy.hero.downloadWin : copy.hero.downloadMac;
  const secondaryUrl = visitorOS === 'windows' ? release.macUrl : release.winUrl;
  const secondaryLabel =
    visitorOS === 'windows' ? copy.hero.downloadMac : copy.hero.downloadWin;

  return (
    <div className="min-h-screen">
      <Navbar
        copy={copy}
        lang={lang}
        onLangChange={setLang}
        themePref={themePref}
        onThemeChange={setThemePref}
        release={release}
      />

      {/* HERO SECTION — Full-Bleed Physical Optical Hardware Studio Stage */}
      <main>
        <section
          className="relative flex min-h-[540px] flex-col justify-between overflow-hidden sm:min-h-[620px] lg:min-h-[680px]"
          style={{
            backgroundColor: isDark ? '#101114' : '#E7E9ED',
          }}
          onMouseMove={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const nx = (e.clientX - rect.left) / rect.width - 0.5;
            const ny = (e.clientY - rect.top) / rect.height - 0.5;
            setHeroParallax({
              x: nx,
              y: ny,
              px: Math.round(e.clientX - rect.left),
              py: Math.round(e.clientY - rect.top),
            });
          }}
          onMouseLeave={() => setHeroParallax((p) => ({ ...p, x: 0, y: 0 }))}
        >
          {/* Full-Bleed Studio Photograph Backdrop (Light & Dark tailored plates, subtle 2.5D pointer depth) */}
          <div className="pointer-events-none absolute inset-0 overflow-hidden">
            <img
              src={isDark ? '/images/hero-studio-dark.jpg' : '/images/hero-studio-light.jpg'}
              alt=""
              aria-hidden="true"
              className="h-full w-full object-cover transition-transform duration-500 ease-out"
              style={{
                objectPosition: isDark ? '74% 58%' : '76% 52%',
                transform: `scale(1.035) translate3d(${(-heroParallax.x * 16).toFixed(1)}px, ${(-heroParallax.y * 10).toFixed(1)}px, 0)`,
              }}
            />
            {/* Optical legibility gradient strictly on left text lane — keeps physical glass object untouched on right */}
            <div
              className="absolute inset-0"
              style={{
                background: isDark
                  ? 'linear-gradient(92deg, rgba(14,15,18,0.82) 0%, rgba(14,15,18,0.52) 44%, rgba(14,15,18,0.08) 74%, transparent 100%)'
                  : 'linear-gradient(92deg, rgba(242,243,245,0.86) 0%, rgba(242,243,245,0.56) 44%, rgba(242,243,245,0.06) 72%, transparent 100%)',
              }}
            />
          </div>

          {/* Foreground Editorial Content (Never leaves half-screen empty at ANY width) */}
          <div className="relative z-10 mx-auto flex w-full max-w-6xl flex-1 items-center px-5 pt-16 pb-12 sm:px-8 sm:pt-20 sm:pb-16">
            <div className="max-w-[540px]">
              <p
                className="font-mono-tech text-[11px] font-medium tracking-[0.14em] uppercase"
                style={{ color: isDark ? 'rgba(244,244,246,0.62)' : 'rgba(20,20,22,0.58)' }}
              >
                {copy.hero.eyebrow}
              </p>

              <h1
                className="mt-4 text-[44px] leading-[1.06] font-bold tracking-[-0.038em] sm:text-[60px]"
                style={{ color: isDark ? '#F5F5F7' : '#111113' }}
              >
                {copy.hero.titleLine1}
                <br />
                {copy.hero.titleLine2}
              </h1>

              <p
                className="mt-5 max-w-[460px] text-[15px] leading-[1.7] sm:text-[16px]"
                style={{ color: isDark ? 'rgba(244,244,246,0.74)' : 'rgba(20,20,22,0.72)' }}
              >
                {copy.hero.subtitle}
              </p>

              {/* Decisive Download CTA Row */}
              <div className="mt-8 flex flex-wrap items-center gap-3">
                <a
                  href={primaryUrl}
                  className="inline-flex items-center gap-2 rounded-xl px-5 py-3 text-sm font-semibold shadow-md transition-opacity hover:opacity-90"
                  style={{
                    backgroundColor: 'var(--ns-cta-bg)',
                    color: 'var(--ns-cta-fg)',
                  }}
                >
                  <Download className="h-4 w-4" />
                  <span>
                    {primaryLabel} · {release.tag}
                  </span>
                </a>

                <a
                  href={secondaryUrl}
                  className="inline-flex items-center gap-2 rounded-xl border px-4 py-3 text-sm font-medium backdrop-blur-md transition-colors"
                  style={{
                    borderColor: isDark ? 'rgba(255,255,255,0.16)' : 'rgba(20,20,22,0.15)',
                    backgroundColor: isDark ? 'rgba(20,20,24,0.55)' : 'rgba(255,255,255,0.68)',
                    color: isDark ? '#F5F5F7' : '#141416',
                  }}
                >
                  <span>{secondaryLabel}</span>
                </a>

                <a
                  href={GITHUB_REPO}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1 px-2 py-2 text-xs font-medium hover:underline"
                  style={{ color: isDark ? 'rgba(244,244,246,0.68)' : 'rgba(20,20,22,0.66)' }}
                >
                  <Github className="h-3.5 w-3.5" />
                  <span>{copy.hero.viewGithub}</span>
                  <ArrowUpRight className="h-3 w-3" />
                </a>
              </div>
            </div>
          </div>

          {/* Quiet Engraved Hardware Telemetry Footer Rail inside Hero */}
          <div
            className="relative z-10 border-t backdrop-blur-sm"
            style={{
              borderColor: isDark ? 'rgba(255,255,255,0.08)' : 'rgba(20,20,22,0.08)',
              backgroundColor: isDark ? 'rgba(14,15,18,0.45)' : 'rgba(246,246,244,0.52)',
            }}
          >
            <div className="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-4 px-5 py-3.5 text-xs sm:px-8">
              <div className="font-mono-tech flex flex-wrap items-center gap-x-6 gap-y-1 text-[11px]">
                <span style={{ color: isDark ? '#F4F4F6' : '#141416' }}>
                  <strong>15 MB</strong>{' '}
                  <span style={{ color: 'var(--ns-ink-muted)' }}>
                    {lang === 'zh' ? '原生体积' : 'Native'}
                  </span>
                </span>
                <span style={{ color: isDark ? '#F4F4F6' : '#141416' }}>
                  <strong>I(X;Y) = 0</strong>{' '}
                  <span style={{ color: 'var(--ns-ink-muted)' }}>
                    {lang === 'zh' ? '防 AI 打码' : 'Anti-AI Redact'}
                  </span>
                </span>
                <span style={{ color: isDark ? '#F4F4F6' : '#141416' }}>
                  <strong>2D-DCT</strong>{' '}
                  <span style={{ color: 'var(--ns-ink-muted)' }}>
                    {lang === 'zh' ? '抗裁剪暗水印' : 'Blind Watermark'}
                  </span>
                </span>
                <span className="hidden sm:inline" style={{ color: isDark ? '#F4F4F6' : '#141416' }}>
                  <strong>0 B</strong>{' '}
                  <span style={{ color: 'var(--ns-ink-muted)' }}>
                    {lang === 'zh' ? '元数据泄露' : 'EXIF Leak'}
                  </span>
                </span>
              </div>

              <a
                href="#pipeline"
                className="font-mono-tech inline-flex items-center gap-1.5 text-[11px] font-medium transition-opacity hover:opacity-80"
                style={{ color: isDark ? 'rgba(244,244,246,0.72)' : 'rgba(20,20,22,0.7)' }}
              >
                <span>{copy.hero.stageHint}</span>
                <ArrowDown className="h-3.5 w-3.5" />
                {heroParallax.px > 0 && (
                  <span className="ml-2 hidden opacity-50 md:inline">
                    ({heroParallax.px},{heroParallax.py})
                  </span>
                )}
              </a>
            </div>
          </div>
        </section>

        {/* SECTION 2: 2.5D OPTICAL 4-LAYER PIPELINE DISSECTION */}
        <OpticalPipeline25D copy={copy} isDark={isDark} />

        {/* SECTION 3: INTERACTIVE ANTI-AI REDACTION LAB */}
        <RedactionLab copy={copy} lang={lang} isDark={isDark} />

        {/* SECTION 4: BIT-EXACT 2D-DCT BLIND WATERMARK LAB */}
        <WatermarkLab copy={copy} />

        {/* SECTION 5: NATIVE DESKTOP WORKFLOW */}
        <WorkflowGrid copy={copy} lang={lang} />

        {/* SECTION 6: ARCHITECTURE SPECS TABLE */}
        <section
          className="border-t py-20 sm:py-24"
          style={{ borderColor: 'var(--ns-border)' }}
        >
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="max-w-3xl">
              <p
                className="font-mono-tech mb-2.5 text-xs font-semibold tracking-wider uppercase"
                style={{ color: 'var(--ns-accent)' }}
              >
                {copy.specs.eyebrow}
              </p>
              <h2 className="text-2xl font-bold tracking-tight sm:text-[32px] sm:leading-tight">
                {copy.specs.title}
              </h2>
              <p className="mt-3 text-sm sm:text-[15px]" style={{ color: 'var(--ns-ink-secondary)' }}>
                {copy.specs.subtitle}
              </p>
            </div>

            <div className="ns-card mt-8 overflow-x-auto rounded-2xl">
              <table className="w-full min-w-[600px] border-collapse text-left text-sm">
                <thead>
                  <tr
                    className="border-b text-xs font-semibold"
                    style={{ borderColor: 'var(--ns-border)', backgroundColor: 'var(--ns-subtle)' }}
                  >
                    <th className="px-5 py-3.5" style={{ color: 'var(--ns-ink-secondary)' }}>
                      {copy.specs.columns[0]}
                    </th>
                    <th className="px-5 py-3.5" style={{ color: 'var(--ns-accent)' }}>
                      {copy.specs.columns[1]}
                    </th>
                    <th className="px-5 py-3.5" style={{ color: 'var(--ns-ink-muted)' }}>
                      {copy.specs.columns[2]}
                    </th>
                  </tr>
                </thead>
                <tbody className="divide-y" style={{ borderColor: 'var(--ns-divider)' }}>
                  {copy.specs.rows.map(([metric, nullshotVal, otherVal]) => (
                    <tr key={metric} style={{ borderColor: 'var(--ns-divider)' }}>
                      <td className="px-5 py-3.5 font-medium">{metric}</td>
                      <td className="px-5 py-3.5 font-semibold">
                        <span className="inline-flex items-center gap-2">
                          <Check className="h-4 w-4 shrink-0" style={{ color: 'var(--ns-green)' }} />
                          <span>{nullshotVal}</span>
                        </span>
                      </td>
                      <td className="px-5 py-3.5" style={{ color: 'var(--ns-ink-secondary)' }}>
                        {otherVal}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        </section>

        {/* SECTION 7: DOWNLOAD HUB */}
        <section
          id="download"
          className="border-t py-20 sm:py-24"
          style={{ borderColor: 'var(--ns-border)', backgroundColor: 'var(--ns-subtle)' }}
        >
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="flex flex-col items-start justify-between gap-6 md:flex-row md:items-end">
              <div className="max-w-2xl">
                <p
                  className="font-mono-tech mb-2.5 text-xs font-semibold tracking-wider uppercase"
                  style={{ color: 'var(--ns-accent)' }}
                >
                  {copy.download.eyebrow}
                </p>
                <h2 className="text-2xl font-bold tracking-tight sm:text-[32px] sm:leading-tight">
                  {copy.download.title}
                </h2>
                <p className="mt-3 text-sm sm:text-[15px]" style={{ color: 'var(--ns-ink-secondary)' }}>
                  {copy.download.subtitle}
                </p>
              </div>
              <a
                href={release.releaseUrl}
                target="_blank"
                rel="noreferrer"
                className="font-mono-tech inline-flex shrink-0 items-center gap-1.5 whitespace-nowrap text-xs font-semibold"
                style={{ color: 'var(--ns-accent)' }}
              >
                <span>{copy.download.allReleases}</span>
                <ArrowUpRight className="h-3.5 w-3.5" />
              </a>
            </div>

            <div className="mt-8 grid gap-5 md:grid-cols-2">
              <a
                href={release.macUrl}
                className="ns-card group flex items-center justify-between gap-4 rounded-2xl p-6 transition-all hover:-translate-y-0.5"
              >
                <div>
                  <div className="font-mono-tech text-[11px] font-semibold" style={{ color: 'var(--ns-accent)' }}>
                    APPLE SILICON · {release.tag}
                  </div>
                  <div className="mt-1.5 text-lg font-bold">{copy.download.macTitle}</div>
                  <p className="mt-1 text-xs leading-relaxed" style={{ color: 'var(--ns-ink-secondary)' }}>
                    {copy.download.macSub}
                  </p>
                </div>
                <span
                  className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl text-white"
                  style={{ backgroundColor: 'var(--ns-accent)' }}
                >
                  <Download className="h-5 w-5" />
                </span>
              </a>

              <a
                href={release.winUrl}
                className="ns-card group flex items-center justify-between gap-4 rounded-2xl p-6 transition-all hover:-translate-y-0.5"
              >
                <div>
                  <div className="font-mono-tech text-[11px] font-semibold" style={{ color: 'var(--ns-accent)' }}>
                    WINDOWS X64 · {release.tag}
                  </div>
                  <div className="mt-1.5 text-lg font-bold">{copy.download.winTitle}</div>
                  <p className="mt-1 text-xs leading-relaxed" style={{ color: 'var(--ns-ink-secondary)' }}>
                    {copy.download.winSub}
                  </p>
                </div>
                <span
                  className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl border"
                  style={{
                    borderColor: 'var(--ns-border)',
                    backgroundColor: 'var(--ns-subtle)',
                    color: 'var(--ns-ink)',
                  }}
                >
                  <Download className="h-5 w-5" />
                </span>
              </a>
            </div>
          </div>
        </section>
      </main>

      {/* MINIMAL FOOTER */}
      <footer
        className="border-t py-8"
        style={{ borderColor: 'var(--ns-border)' }}
      >
        <div className="mx-auto flex max-w-6xl flex-col items-center justify-between gap-4 px-4 text-xs sm:flex-row sm:px-6">
          <div className="flex items-center gap-2.5">
            <img
              src="/images/app-icon-192.png"
              alt="NullShot"
              className="h-5 w-5 rounded"
              width={20}
              height={20}
            />
            <span className="font-semibold">NullShot</span>
            <span style={{ color: 'var(--ns-ink-muted)' }}>·</span>
            <span style={{ color: 'var(--ns-ink-secondary)' }}>{copy.download.footerNote}</span>
          </div>

          <div className="flex items-center gap-5" style={{ color: 'var(--ns-ink-secondary)' }}>
            <a href={GITHUB_REPO} target="_blank" rel="noreferrer" className="hover:underline">
              GitHub
            </a>
            <a href={`${GITHUB_REPO}/releases`} target="_blank" rel="noreferrer" className="hover:underline">
              Releases
            </a>
            <a
              href={`${GITHUB_REPO}/blob/main/LICENSE`}
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-1 hover:underline"
            >
              <Shield className="h-3.5 w-3.5" />
              GPL-3.0
            </a>
          </div>
        </div>
      </footer>
    </div>
  );
}

export default App;

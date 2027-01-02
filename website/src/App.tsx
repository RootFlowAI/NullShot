import { useEffect, useState } from 'react';
import { ArrowUpRight, Check, Download, Github, Shield } from 'lucide-react';
import { COPY, type Lang } from './lib/i18n';
import {
  detectOS,
  FALLBACK_RELEASE,
  fetchLatestRelease,
  GITHUB_REPO,
  type ReleaseInfo,
} from './lib/release';
import { Navbar, type ThemePref } from './components/Navbar';
import { HeroViewfinder } from './components/HeroViewfinder';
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

      {/* HERO SECTION — Asymmetric Swiss Editorial Split (Zero AI SaaS Clichés) */}
      <main>
        <section className="relative pt-10 pb-20 sm:pt-14 sm:pb-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="grid items-center gap-10 lg:grid-cols-12 lg:gap-12">
              {/* Left Editorial Column */}
              <div className="lg:col-span-5">
                {/* Bare tactile app icon + quiet version index (no pill badge!) */}
                <div className="flex items-center gap-3.5">
                  <img
                    src="/images/app-icon-192.png"
                    alt="NullShot App Icon"
                    className="h-13 w-13 rounded-[14px] shadow-md"
                    width={52}
                    height={52}
                  />
                  <div>
                    <div className="text-sm font-semibold tracking-tight">NullShot</div>
                    <div
                      className="font-mono-tech text-[11px]"
                      style={{ color: 'var(--ns-ink-muted)' }}
                    >
                      {release.tag} · macOS &amp; Windows
                    </div>
                  </div>
                </div>

                {/* Single-ink monumental typography (no split-color gimmick) */}
                <h1 className="mt-7 text-[40px] leading-[1.06] font-bold tracking-[-0.035em] sm:text-[52px]">
                  {copy.hero.titleLine1}
                  <br />
                  {copy.hero.titleLine2}
                </h1>

                <p
                  className="mt-5 max-w-md text-[15px] leading-[1.68]"
                  style={{ color: 'var(--ns-ink-secondary)' }}
                >
                  {copy.hero.subtitle}
                </p>

                {/* Decisive primary action + quiet understated links */}
                <div className="mt-8 flex flex-wrap items-center gap-4">
                  <a
                    href={primaryUrl}
                    className="inline-flex items-center gap-2 rounded-xl px-5 py-3 text-sm font-semibold transition-opacity hover:opacity-88"
                    style={{
                      backgroundColor: 'var(--ns-cta-bg)',
                      color: 'var(--ns-cta-fg)',
                    }}
                  >
                    <Download className="h-4 w-4" />
                    <span>{primaryLabel}</span>
                  </a>

                  <a
                    href={secondaryUrl}
                    className="text-sm font-medium underline-offset-4 hover:underline"
                    style={{ color: 'var(--ns-ink-secondary)' }}
                  >
                    {secondaryLabel}
                  </a>
                </div>

                <div className="mt-4 flex items-center gap-4 text-xs" style={{ color: 'var(--ns-ink-muted)' }}>
                  <a
                    href={GITHUB_REPO}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 hover:underline"
                    style={{ color: 'var(--ns-ink-secondary)' }}
                  >
                    <Github className="h-3.5 w-3.5" />
                    <span>{copy.hero.viewGithub}</span>
                    <ArrowUpRight className="h-3 w-3" />
                  </a>
                  <span>·</span>
                  <span className="font-mono-tech">GPL-3.0</span>
                </div>

                {/* Leica-style engraved hardware datum strip */}
                <div
                  className="mt-10 grid grid-cols-3 gap-4 border-t pt-5"
                  style={{ borderColor: 'var(--ns-border)' }}
                >
                  <div>
                    <div className="font-mono-tech text-lg font-semibold tracking-tight">15 MB</div>
                    <div className="mt-0.5 text-[11px]" style={{ color: 'var(--ns-ink-muted)' }}>
                      {lang === 'zh' ? 'Rust 原生体积' : 'Native binary'}
                    </div>
                  </div>
                  <div>
                    <div className="font-mono-tech text-lg font-semibold tracking-tight">0 B</div>
                    <div className="mt-0.5 text-[11px]" style={{ color: 'var(--ns-ink-muted)' }}>
                      {lang === 'zh' ? '导出元数据' : 'Leaked EXIF'}
                    </div>
                  </div>
                  <div>
                    <div className="font-mono-tech text-lg font-semibold tracking-tight">100%</div>
                    <div className="mt-0.5 text-[11px]" style={{ color: 'var(--ns-ink-muted)' }}>
                      {lang === 'zh' ? '离线零遥测' : 'Offline local'}
                    </div>
                  </div>
                </div>
              </div>

              {/* Right Full-Presence Live Capture Stage */}
              <div className="lg:col-span-7">
                <HeroViewfinder copy={copy} lang={lang} isDark={isDark} />
              </div>
            </div>
          </div>
        </section>

        {/* SECTION 2: 2.5D OPTICAL 4-LAYER PIPELINE DISSECTION */}
        <OpticalPipeline25D copy={copy} isDark={isDark} />

        {/* SECTION 3: INTERACTIVE ANTI-AI REDACTION LAB */}
        <RedactionLab copy={copy} />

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
            <div className="max-w-2xl">
              <p
                className="font-mono-tech mb-2.5 text-xs font-semibold tracking-wider uppercase"
                style={{ color: 'var(--ns-accent)' }}
              >
                {copy.specs.eyebrow}
              </p>
              <h2 className="text-2xl font-bold tracking-tight sm:text-4xl">
                {copy.specs.title}
              </h2>
              <p className="mt-3 text-sm sm:text-base" style={{ color: 'var(--ns-ink-secondary)' }}>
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
              <div className="max-w-xl">
                <p
                  className="font-mono-tech mb-2.5 text-xs font-semibold tracking-wider uppercase"
                  style={{ color: 'var(--ns-accent)' }}
                >
                  {copy.download.eyebrow}
                </p>
                <h2 className="text-3xl font-bold tracking-tight sm:text-4xl">
                  {copy.download.title}
                </h2>
                <p className="mt-3 text-sm sm:text-base" style={{ color: 'var(--ns-ink-secondary)' }}>
                  {copy.download.subtitle}
                </p>
              </div>
              <a
                href={release.releaseUrl}
                target="_blank"
                rel="noreferrer"
                className="font-mono-tech inline-flex items-center gap-1.5 text-xs font-semibold"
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

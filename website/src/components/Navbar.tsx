import { Monitor, Moon, Sun, Download, Github } from 'lucide-react';
import type { Copy, Lang } from '../lib/i18n';
import { GITHUB_REPO, type ReleaseInfo } from '../lib/release';

export type ThemePref = 'system' | 'light' | 'dark';

interface NavbarProps {
  copy: Copy;
  lang: Lang;
  onLangChange: (lang: Lang) => void;
  themePref: ThemePref;
  onThemeChange: (pref: ThemePref) => void;
  release: ReleaseInfo;
}

export function Navbar({
  copy,
  lang,
  onLangChange,
  themePref,
  onThemeChange,
  release,
}: NavbarProps) {
  return (
    <header
      className="sticky top-0 z-50 border-b backdrop-blur-md"
      style={{
        backgroundColor: 'color-mix(in srgb, var(--ns-bg) 86%, transparent)',
        borderColor: 'var(--ns-border)',
      }}
    >
      <div className="mx-auto flex h-14 max-w-6xl items-center justify-between px-4 sm:px-6">
        {/* Brand */}
        <a href="#" className="flex items-center gap-2.5 text-sm font-semibold tracking-tight">
          <img
            src="/images/app-icon-192.png"
            alt="NullShot"
            className="h-7 w-7 rounded-lg"
            width={28}
            height={28}
          />
          <span className="text-[15px] font-semibold tracking-tight">NullShot</span>
          <span
            className="font-mono-tech hidden rounded-md border px-1.5 py-0.5 text-[11px] font-medium sm:inline-block"
            style={{
              borderColor: 'var(--ns-border)',
              backgroundColor: 'var(--ns-subtle)',
              color: 'var(--ns-ink-secondary)',
            }}
          >
            {release.tag}
          </span>
        </a>

        {/* Navigation Links */}
        <nav className="hidden items-center gap-6 text-[13px] font-medium md:flex">
          {[
            { href: '#pipeline', label: copy.nav.pipeline },
            { href: '#redaction-lab', label: copy.nav.redaction },
            { href: '#watermark-lab', label: copy.nav.watermark },
            { href: '#workflow', label: copy.nav.workflow },
          ].map((item) => (
            <a
              key={item.href}
              href={item.href}
              className="whitespace-nowrap transition-colors hover:opacity-100"
              style={{ color: 'var(--ns-ink-secondary)' }}
            >
              {item.label}
            </a>
          ))}
        </nav>

        {/* Right Controls */}
        <div className="flex items-center gap-2">
          {/* Lang switch */}
          <button
            type="button"
            onClick={() => onLangChange(lang === 'zh' ? 'en' : 'zh')}
            className="font-mono-tech cursor-pointer rounded-md border px-2 py-1 text-[11px] font-medium transition-colors"
            style={{
              borderColor: 'var(--ns-border)',
              backgroundColor: 'var(--ns-surface)',
              color: 'var(--ns-ink-secondary)',
            }}
            aria-label="Toggle language"
          >
            {lang === 'zh' ? 'EN' : '中文'}
          </button>

          {/* 3-State Theme Switcher: System / Light / Dark */}
          <div
            className="flex items-center rounded-md border p-0.5"
            style={{
              borderColor: 'var(--ns-border)',
              backgroundColor: 'var(--ns-subtle)',
            }}
            role="radiogroup"
            aria-label="Appearance"
          >
            {(
              [
                { key: 'system', icon: Monitor, title: copy.theme.system },
                { key: 'light', icon: Sun, title: copy.theme.light },
                { key: 'dark', icon: Moon, title: copy.theme.dark },
              ] as const
            ).map(({ key, icon: Icon, title }) => {
              const active = themePref === key;
              return (
                <button
                  key={key}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  title={title}
                  onClick={() => onThemeChange(key)}
                  className="cursor-pointer rounded-[5px] p-1 transition-all"
                  style={{
                    backgroundColor: active ? 'var(--ns-surface)' : 'transparent',
                    color: active ? 'var(--ns-ink)' : 'var(--ns-ink-muted)',
                    boxShadow: active ? 'var(--ns-shadow-sm)' : 'none',
                  }}
                >
                  <Icon className="h-3.5 w-3.5" />
                </button>
              );
            })}
          </div>

          <a
            href={GITHUB_REPO}
            target="_blank"
            rel="noreferrer"
            className="hidden items-center gap-1.5 rounded-md border px-2.5 py-1.5 text-xs font-medium transition-colors sm:inline-flex"
            style={{
              borderColor: 'var(--ns-border)',
              backgroundColor: 'var(--ns-surface)',
              color: 'var(--ns-ink)',
            }}
          >
            <Github className="h-3.5 w-3.5" />
            <span>GitHub</span>
          </a>

          <a
            href="#download"
            className="inline-flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-semibold transition-opacity hover:opacity-88"
            style={{ backgroundColor: 'var(--ns-cta-bg)', color: 'var(--ns-cta-fg)' }}
          >
            <Download className="h-3.5 w-3.5" />
            <span>{copy.nav.download}</span>
          </a>
        </div>
      </div>
    </header>
  );
}

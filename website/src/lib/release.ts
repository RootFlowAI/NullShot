export interface ReleaseInfo {
  tag: string;
  publishedAt: string;
  releaseUrl: string;
  macUrl: string;
  winUrl: string;
}

export const GITHUB_REPO = 'https://github.com/RootFlowAI/NullShot';
export const FALLBACK_RELEASE: ReleaseInfo = {
  tag: 'v0.3.7',
  publishedAt: '2027-01-02',
  releaseUrl: `${GITHUB_REPO}/releases/latest`,
  macUrl: `${GITHUB_REPO}/releases/latest`,
  winUrl: `${GITHUB_REPO}/releases/latest`,
};

export function detectOS(): 'macos' | 'windows' | 'other' {
  if (typeof navigator === 'undefined') return 'macos';
  const ua = (navigator.userAgent || '').toLowerCase();
  if (ua.includes('win')) return 'windows';
  if (ua.includes('mac')) return 'macos';
  return 'macos';
}

export async function fetchLatestRelease(): Promise<ReleaseInfo> {
  try {
    const res = await fetch('https://api.github.com/repos/RootFlowAI/NullShot/releases/latest', {
      headers: { Accept: 'application/vnd.github+json' },
    });
    if (!res.ok) return FALLBACK_RELEASE;
    const json = (await res.json()) as {
      tag_name?: string;
      published_at?: string;
      html_url?: string;
      assets?: Array<{ name?: string; browser_download_url?: string }>;
    };
    const assets = json.assets ?? [];
    const macAsset = assets.find((a) => (a.name ?? '').toLowerCase().endsWith('.dmg'));
    const winAsset = assets.find((a) => {
      const n = (a.name ?? '').toLowerCase();
      return n.includes('win') && (n.endsWith('.zip') || n.endsWith('.exe'));
    });
    const releaseUrl = json.html_url || FALLBACK_RELEASE.releaseUrl;
    return {
      tag: json.tag_name || FALLBACK_RELEASE.tag,
      publishedAt: (json.published_at || '').slice(0, 10) || FALLBACK_RELEASE.publishedAt,
      releaseUrl,
      macUrl: macAsset?.browser_download_url || releaseUrl,
      winUrl: winAsset?.browser_download_url || releaseUrl,
    };
  } catch {
    return FALLBACK_RELEASE;
  }
}

import { useCallback, useEffect, useRef, useState } from 'react';
import {
  CheckCircle2,
  Crop,
  FileWarning,
  ImageDown,
  KeyRound,
  RotateCcw,
  ScanSearch,
  ShieldCheck,
  SunMedium,
  Upload,
} from 'lucide-react';
import type { Copy } from '../lib/i18n';
import {
  computePsnrDb,
  embedBlindWatermark,
  extractBlindWatermark,
  type BlindWatermarkResult,
} from '../lib/blindWatermark';

interface WatermarkLabProps {
  copy: Copy;
}

const SAMPLE_W = 512;
const SAMPLE_H = 320;

/**
 * Draws a rich photographic-like studio architecture / UI dashboard sample
 * so 2D-DCT embedding has realistic mid-frequency energy across all 128x128 tiles.
 */
function drawSampleStudioImage(ctx: CanvasRenderingContext2D) {
  // Warm/cool studio gradient backdrop
  const grad = ctx.createLinearGradient(0, 0, SAMPLE_W, SAMPLE_H);
  grad.addColorStop(0, '#DCE4EE');
  grad.addColorStop(0.5, '#C4D1E0');
  grad.addColorStop(1, '#AEBDCF');
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, SAMPLE_W, SAMPLE_H);

  // Architectural geometric texture
  ctx.strokeStyle = 'rgba(28, 36, 48, 0.08)';
  ctx.lineWidth = 1;
  for (let x = 0; x < SAMPLE_W; x += 24) {
    ctx.beginPath();
    ctx.moveTo(x, 0);
    ctx.lineTo(x, SAMPLE_H);
    ctx.stroke();
  }
  for (let y = 0; y < SAMPLE_H; y += 24) {
    ctx.beginPath();
    ctx.moveTo(0, y);
    ctx.lineTo(SAMPLE_W, y);
    ctx.stroke();
  }

  // Mock confidential design spec card (studio neutral surface avoids 255 white saturation under +brightness shift)
  ctx.fillStyle = '#D5DCE6';
  ctx.beginPath();
  ctx.roundRect(36, 30, 440, 260, 14);
  ctx.fill();
  ctx.strokeStyle = '#B4C0D0';
  ctx.lineWidth = 1;
  ctx.stroke();

  // Header strip
  ctx.fillStyle = '#252932';
  ctx.beginPath();
  ctx.roundRect(36, 30, 440, 48, [14, 14, 0, 0]);
  ctx.fill();

  ctx.fillStyle = '#E2E8F0';
  ctx.font = '600 13px "Inter", sans-serif';
  ctx.fillText('Q3 Architecture Blueprint — Internal Only', 56, 59);

  // Data rows & chart bars
  ctx.fillStyle = '#334155';
  ctx.font = '500 11.5px "JetBrains Mono", monospace';
  ctx.fillText('CLUSTER   us-west-2 / ap-east-1', 56, 108);
  ctx.fillText('THROUGHPUT 142,800 req/s  P99: 11.4ms', 56, 130);
  ctx.fillText('STATUS     CONFIDENTIAL · DO NOT DISTRIBUTE', 56, 152);

  // Mini bar graph with distinct mid-tones
  const barHeights = [34, 58, 44, 72, 65, 86, 62, 92, 78, 84];
  barHeights.forEach((h, i) => {
    const bx = 56 + i * 39;
    const by = 266 - h;
    ctx.fillStyle = i >= 7 ? '#007AFF' : '#64748B';
    ctx.beginPath();
    ctx.roundRect(bx, by, 26, h, 4);
    ctx.fill();
  });
}

export function WatermarkLab({ copy }: WatermarkLabProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const [tab, setTab] = useState<'sandbox' | 'verify'>('sandbox');
  const [payload, setPayload] = useState('ID:ryan|270102|#74A3B2');
  const [secretKey, setSecretKey] = useState('nullshot-demo-key');
  const [embedded, setEmbedded] = useState(false);
  const [psnrDb, setPsnrDb] = useState<number | null>(null);
  const [attacks, setAttacks] = useState<string[]>([]);
  const [dims, setDims] = useState<{ w: number; h: number }>({ w: SAMPLE_W, h: SAMPLE_H });
  const [result, setResult] = useState<BlindWatermarkResult | null>(null);
  const [verifyFailed, setVerifyFailed] = useState(false);

  // Real image verifier state
  const [uploadedName, setUploadedName] = useState<string | null>(null);
  const [uploadedData, setUploadedData] = useState<ImageData | null>(null);
  const [uploadedPreviewUrl, setUploadedPreviewUrl] = useState<string | null>(null);
  const [verifyKey, setVerifyKey] = useState('nullshot-demo-key');
  const [verifyResult, setVerifyResult] = useState<BlindWatermarkResult | null>(null);
  const [verifyNotFound, setVerifyNotFound] = useState(false);

  const resetSandbox = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    canvas.width = SAMPLE_W;
    canvas.height = SAMPLE_H;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return;
    drawSampleStudioImage(ctx);
    setDims({ w: SAMPLE_W, h: SAMPLE_H });
    setEmbedded(false);
    setPsnrDb(null);
    setAttacks([]);
    setResult(null);
    setVerifyFailed(false);
  }, []);

  useEffect(() => {
    if (tab === 'sandbox') {
      resetSandbox();
    }
  }, [tab, resetSandbox]);

  const handleEmbed = () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    canvas.width = SAMPLE_W;
    canvas.height = SAMPLE_H;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return;

    drawSampleStudioImage(ctx);
    const orig = ctx.getImageData(0, 0, SAMPLE_W, SAMPLE_H);
    const origCopy = new Uint8ClampedArray(orig.data);

    const ok = embedBlindWatermark(orig, payload.trim() || 'ID:nullshot', secretKey, 28.0);
    if (!ok) return;

    ctx.putImageData(orig, 0, 0);
    setDims({ w: SAMPLE_W, h: SAMPLE_H });
    setPsnrDb(computePsnrDb(origCopy, orig.data));
    setEmbedded(true);
    setAttacks([]);
    setResult(null);
    setVerifyFailed(false);
  };

  const handleAttackJpeg = () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dataUrl = canvas.toDataURL('image/jpeg', 0.72);
    const img = new Image();
    img.onload = () => {
      const ctx = canvas.getContext('2d', { willReadFrequently: true });
      if (!ctx) return;
      ctx.drawImage(img, 0, 0);
      setAttacks((prev) => [...prev, 'JPEG Q=72']);
      setResult(null);
      setVerifyFailed(false);
    };
    img.src = dataUrl;
  };

  const handleAttackCrop = () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const w = canvas.width;
    const h = canvas.height;
    // Unaligned pixel crop (non-multiple of 8!) while keeping >= 220x190 for multi-tile phase lock
    const cropX = Math.min(83, Math.floor(w * 0.21));
    const cropY = Math.min(53, Math.floor(h * 0.19));
    const newW = Math.max(196, w - cropX - 45);
    const newH = Math.max(172, h - cropY - 37);
    if (newW >= w && newH >= h) return;

    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return;
    const sub = ctx.getImageData(cropX, cropY, newW, newH);
    canvas.width = newW;
    canvas.height = newH;
    const ctx2 = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx2) return;
    ctx2.putImageData(sub, 0, 0);
    setDims({ w: newW, h: newH });
    setAttacks((prev) => [...prev, `Crop(${cropX},${cropY})`]);
    setResult(null);
    setVerifyFailed(false);
  };

  const handleAttackBright = () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return;
    const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
    const d = imgData.data;
    for (let i = 0; i < d.length; i += 4) {
      d[i] = Math.min(255, Math.round(d[i] + 18));
      d[i + 1] = Math.min(255, Math.round(d[i + 1] + 18));
      d[i + 2] = Math.min(255, Math.round(d[i + 2] + 18));
    }
    ctx.putImageData(imgData, 0, 0);
    setAttacks((prev) => [...prev, '+12% Luma']);
    setResult(null);
    setVerifyFailed(false);
  };

  const handleExtract = () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return;
    const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
    const res = extractBlindWatermark(imgData, secretKey);
    setResult(res);
    setVerifyFailed(!res);
  };

  const loadVerifyFile = (file: File) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const off = document.createElement('canvas');
      off.width = img.naturalWidth;
      off.height = img.naturalHeight;
      const ctx = off.getContext('2d', { willReadFrequently: true });
      if (!ctx) return;
      ctx.drawImage(img, 0, 0);
      const imgData = ctx.getImageData(0, 0, off.width, off.height);
      setUploadedName(`${file.name} (${off.width}×${off.height})`);
      setUploadedData(imgData);
      setUploadedPreviewUrl(url);
      const decoded = extractBlindWatermark(imgData, verifyKey);
      setVerifyResult(decoded);
      setVerifyNotFound(!decoded);
    };
    img.src = url;
  };

  const handleReVerifyUploaded = () => {
    if (!uploadedData) return;
    const decoded = extractBlindWatermark(uploadedData, verifyKey);
    setVerifyResult(decoded);
    setVerifyNotFound(!decoded);
  };

  return (
    <section
      id="watermark-lab"
      className="border-t py-20 sm:py-28"
      style={{ borderColor: 'var(--ns-border)' }}
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6">
        {/* Header + Mode Tabs */}
        <div className="flex flex-col justify-between gap-6 lg:flex-row lg:items-end">
          <div className="max-w-3xl">
            <p
              className="font-mono-tech mb-2.5 text-xs font-semibold tracking-wider uppercase"
              style={{ color: 'var(--ns-green)' }}
            >
              {copy.watermarkLab.eyebrow}
            </p>
            <h2 className="text-2xl font-bold tracking-tight sm:text-[32px] sm:leading-tight">
              {copy.watermarkLab.title}
            </h2>
            <p className="mt-3 text-sm leading-relaxed sm:text-[15px]" style={{ color: 'var(--ns-ink-secondary)' }}>
              {copy.watermarkLab.subtitle}
            </p>
          </div>

          <div
            className="flex shrink-0 items-center rounded-lg border p-0.5 text-xs"
            style={{ borderColor: 'var(--ns-border)', backgroundColor: 'var(--ns-subtle)' }}
          >
            <button
              type="button"
              onClick={() => setTab('sandbox')}
              className="cursor-pointer rounded-md px-3.5 py-1.5 font-semibold transition-all"
              style={{
                backgroundColor: tab === 'sandbox' ? 'var(--ns-surface)' : 'transparent',
                color: tab === 'sandbox' ? 'var(--ns-ink)' : 'var(--ns-ink-secondary)',
                boxShadow: tab === 'sandbox' ? 'var(--ns-shadow-sm)' : 'none',
              }}
            >
              {copy.watermarkLab.tabSandbox}
            </button>
            <button
              type="button"
              onClick={() => setTab('verify')}
              className="cursor-pointer rounded-md px-3.5 py-1.5 font-semibold transition-all"
              style={{
                backgroundColor: tab === 'verify' ? 'var(--ns-surface)' : 'transparent',
                color: tab === 'verify' ? 'var(--ns-ink)' : 'var(--ns-ink-secondary)',
                boxShadow: tab === 'verify' ? 'var(--ns-shadow-sm)' : 'none',
              }}
            >
              {copy.watermarkLab.tabVerify}
            </button>
          </div>
        </div>

        {/* Main Panel */}
        {tab === 'sandbox' ? (
          <div className="ns-stage-shell mt-8 grid overflow-hidden rounded-2xl lg:grid-cols-12">
            {/* Left Control Deck */}
            <div
              className="flex flex-col justify-between gap-5 border-b p-5 sm:p-6 lg:col-span-5 lg:border-r lg:border-b-0"
              style={{ borderColor: 'var(--ns-border)', backgroundColor: 'var(--ns-subtle)' }}
            >
              <div className="space-y-4">
                <div>
                  <label
                    className="font-mono-tech mb-1.5 block text-[11px] font-semibold uppercase"
                    style={{ color: 'var(--ns-ink-secondary)' }}
                  >
                    {copy.watermarkLab.payloadLabel}
                  </label>
                  <input
                    type="text"
                    value={payload}
                    maxLength={28}
                    onChange={(e) => setPayload(e.target.value)}
                    className="font-mono-tech w-full rounded-lg border px-3 py-2 text-xs outline-none focus:ring-2"
                    style={{
                      borderColor: 'var(--ns-border)',
                      backgroundColor: 'var(--ns-surface)',
                      color: 'var(--ns-ink)',
                    }}
                  />
                </div>

                <div>
                  <label
                    className="font-mono-tech mb-1.5 flex items-center gap-1.5 text-[11px] font-semibold uppercase"
                    style={{ color: 'var(--ns-ink-secondary)' }}
                  >
                    <KeyRound className="h-3.5 w-3.5" />
                    {copy.watermarkLab.keyLabel}
                  </label>
                  <input
                    type="text"
                    value={secretKey}
                    onChange={(e) => setSecretKey(e.target.value)}
                    className="font-mono-tech w-full rounded-lg border px-3 py-2 text-xs outline-none focus:ring-2"
                    style={{
                      borderColor: 'var(--ns-border)',
                      backgroundColor: 'var(--ns-surface)',
                      color: 'var(--ns-ink)',
                    }}
                  />
                </div>

                {/* Primary Embed / Extract Buttons */}
                <div className="grid grid-cols-1 gap-2 pt-1 sm:grid-cols-2 lg:grid-cols-1">
                  <button
                    type="button"
                    onClick={handleEmbed}
                    className="inline-flex cursor-pointer items-center justify-center gap-1.5 rounded-lg px-4 py-2.5 text-xs font-semibold text-white transition-opacity hover:opacity-92"
                    style={{ backgroundColor: 'var(--ns-accent)' }}
                  >
                    <ShieldCheck className="h-4 w-4" />
                    {copy.watermarkLab.embedBtn}
                  </button>

                  <button
                    type="button"
                    onClick={handleExtract}
                    className="inline-flex cursor-pointer items-center justify-center gap-1.5 rounded-lg border px-4 py-2.5 text-xs font-semibold transition-colors"
                    style={{
                      borderColor: 'var(--ns-border)',
                      backgroundColor: 'var(--ns-surface)',
                      color: 'var(--ns-ink)',
                    }}
                  >
                    <ScanSearch className="h-4 w-4" />
                    {copy.watermarkLab.extractBtn}
                  </button>
                </div>

                {/* Torture / Attack Buttons */}
                <div className="pt-2">
                  <div
                    className="font-mono-tech mb-2 text-[11px] font-semibold uppercase"
                    style={{ color: 'var(--ns-ink-muted)' }}
                  >
                    STRESS TESTS
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <button
                      type="button"
                      disabled={!embedded}
                      onClick={handleAttackJpeg}
                      className="inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-md border px-2.5 py-1.5 text-xs font-medium disabled:cursor-not-allowed disabled:opacity-45"
                      style={{
                        borderColor: 'var(--ns-border)',
                        backgroundColor: 'var(--ns-surface)',
                        color: 'var(--ns-ink)',
                      }}
                    >
                      <ImageDown className="h-3.5 w-3.5" />
                      {copy.watermarkLab.attackJpeg}
                    </button>
                    <button
                      type="button"
                      disabled={!embedded}
                      onClick={handleAttackCrop}
                      className="inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-md border px-2.5 py-1.5 text-xs font-medium disabled:cursor-not-allowed disabled:opacity-45"
                      style={{
                        borderColor: 'var(--ns-border)',
                        backgroundColor: 'var(--ns-surface)',
                        color: 'var(--ns-ink)',
                      }}
                    >
                      <Crop className="h-3.5 w-3.5" />
                      {copy.watermarkLab.attackCrop}
                    </button>
                    <button
                      type="button"
                      disabled={!embedded}
                      onClick={handleAttackBright}
                      className="inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-md border px-2.5 py-1.5 text-xs font-medium disabled:cursor-not-allowed disabled:opacity-45"
                      style={{
                        borderColor: 'var(--ns-border)',
                        backgroundColor: 'var(--ns-surface)',
                        color: 'var(--ns-ink)',
                      }}
                    >
                      <SunMedium className="h-3.5 w-3.5" />
                      {copy.watermarkLab.attackBright}
                    </button>
                  </div>
                </div>
              </div>

              {/* Privacy & Reset Footer */}
              <div className="flex items-center justify-between border-t pt-3 text-xs" style={{ borderColor: 'var(--ns-border)' }}>
                <span className="font-mono-tech text-[11px]" style={{ color: 'var(--ns-ink-muted)' }}>
                  {copy.watermarkLab.privacyNote}
                </span>
                <button
                  type="button"
                  onClick={resetSandbox}
                  className="inline-flex cursor-pointer items-center gap-1 font-medium"
                  style={{ color: 'var(--ns-ink-secondary)' }}
                >
                  <RotateCcw className="h-3.5 w-3.5" />
                  {copy.watermarkLab.resetBtn}
                </button>
              </div>
            </div>

            {/* Right Live Canvas & Forensic Decode Output */}
            <div className="flex flex-col justify-between p-5 sm:p-6 lg:col-span-7">
              <div>
                <div className="font-mono-tech mb-3 flex flex-wrap items-center justify-between gap-2 text-[11px]">
                  <span style={{ color: 'var(--ns-ink-secondary)' }}>
                    BUFFER: {dims.w}×{dims.h} px
                    {attacks.length > 0 ? ` · ${attacks.join(' → ')}` : ''}
                  </span>
                  {psnrDb !== null && (
                    <span
                      className="rounded px-2 py-0.5 font-semibold"
                      style={{ backgroundColor: 'var(--ns-green-soft)', color: 'var(--ns-green)' }}
                    >
                      {copy.watermarkLab.psnrLabel}: {psnrDb.toFixed(1)} dB
                    </span>
                  )}
                </div>

                <div
                  className="ns-drafting-grid flex min-h-[260px] items-center justify-center rounded-xl border p-4"
                  style={{ borderColor: 'var(--ns-border)', backgroundColor: 'var(--ns-well)' }}
                >
                  <canvas
                    ref={canvasRef}
                    width={SAMPLE_W}
                    height={SAMPLE_H}
                    className="max-h-[300px] max-w-full rounded-lg shadow-md"
                  />
                </div>
              </div>

              {/* Decode Readout Console */}
              <div
                className="mt-4 rounded-xl border p-4"
                style={{
                  borderColor: result
                    ? 'var(--ns-green)'
                    : verifyFailed
                      ? 'var(--ns-danger)'
                      : 'var(--ns-border)',
                  backgroundColor: result
                    ? 'var(--ns-green-soft)'
                    : 'var(--ns-subtle)',
                }}
              >
                {result ? (
                  <div>
                    <div className="flex items-center gap-2 text-xs font-semibold" style={{ color: 'var(--ns-green)' }}>
                      <CheckCircle2 className="h-4 w-4" />
                      <span>{copy.watermarkLab.statusDecoded}</span>
                    </div>
                    <div className="font-mono-tech mt-2 text-base font-bold tracking-tight">
                      {result.text}
                    </div>
                    <div
                      className="font-mono-tech mt-2 flex flex-wrap gap-x-4 gap-y-1 text-[11px]"
                      style={{ color: 'var(--ns-ink-secondary)' }}
                    >
                      <span>CRC-16: PASS</span>
                      <span>CONFIDENCE: {Math.round(result.confidence * 100)}%</span>
                      <span>
                        PHASE LOCK: ({result.detectedOffset[0]}, {result.detectedOffset[1]}) px
                      </span>
                      <span>BLOCKS: {result.blocksUsed}</span>
                      <span>TIME: {result.elapsedMs} ms</span>
                    </div>
                  </div>
                ) : verifyFailed ? (
                  <div className="flex items-center gap-2 text-xs font-medium" style={{ color: 'var(--ns-danger)' }}>
                    <FileWarning className="h-4 w-4 shrink-0" />
                    <span>{copy.watermarkLab.statusFailed}</span>
                  </div>
                ) : (
                  <div className="text-xs" style={{ color: 'var(--ns-ink-secondary)' }}>
                    {embedded ? copy.watermarkLab.statusEmbedded : copy.watermarkLab.statusClean}
                  </div>
                )}
              </div>
            </div>
          </div>
        ) : (
          /* Tab 2: Real NullShot Image Drop-Zone Verifier */
          <div className="ns-stage-shell mt-8 rounded-2xl p-6">
            <div className="grid gap-6 lg:grid-cols-12">
              <div className="space-y-4 lg:col-span-5">
                <div>
                  <label
                    className="font-mono-tech mb-1.5 flex items-center gap-1.5 text-[11px] font-semibold uppercase"
                    style={{ color: 'var(--ns-ink-secondary)' }}
                  >
                    <KeyRound className="h-3.5 w-3.5" />
                    {copy.watermarkLab.keyLabel}
                  </label>
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={verifyKey}
                      onChange={(e) => setVerifyKey(e.target.value)}
                      className="font-mono-tech flex-1 rounded-lg border px-3 py-2 text-xs outline-none"
                      style={{
                        borderColor: 'var(--ns-border)',
                        backgroundColor: 'var(--ns-subtle)',
                        color: 'var(--ns-ink)',
                      }}
                    />
                    <button
                      type="button"
                      disabled={!uploadedData}
                      onClick={handleReVerifyUploaded}
                      className="cursor-pointer rounded-lg px-3.5 py-2 text-xs font-semibold text-white disabled:opacity-45"
                      style={{ backgroundColor: 'var(--ns-accent)' }}
                    >
                      <ScanSearch className="h-4 w-4" />
                    </button>
                  </div>
                </div>

                {/* Dropzone */}
                <div
                  onDragOver={(e) => e.preventDefault()}
                  onDrop={(e) => {
                    e.preventDefault();
                    const file = e.dataTransfer.files?.[0];
                    if (file) loadVerifyFile(file);
                  }}
                  onClick={() => fileInputRef.current?.click()}
                  className="flex cursor-pointer flex-col items-center justify-center rounded-xl border-2 border-dashed p-8 text-center transition-colors"
                  style={{
                    borderColor: 'var(--ns-border)',
                    backgroundColor: 'var(--ns-subtle)',
                  }}
                >
                  <Upload className="h-7 w-7" style={{ color: 'var(--ns-accent)' }} />
                  <p className="mt-3 text-sm font-semibold">{copy.watermarkLab.dropTitle}</p>
                  <p className="mt-1 text-xs" style={{ color: 'var(--ns-ink-secondary)' }}>
                    {copy.watermarkLab.dropSub}
                  </p>
                  <input
                    ref={fileInputRef}
                    type="file"
                    accept="image/png,image/jpeg,image/webp"
                    className="hidden"
                    onChange={(e) => {
                      const f = e.target.files?.[0];
                      if (f) loadVerifyFile(f);
                    }}
                  />
                </div>
              </div>

              <div className="flex flex-col justify-between gap-4 lg:col-span-7">
                <div
                  className="ns-drafting-grid flex min-h-[220px] items-center justify-center rounded-xl border p-4"
                  style={{ borderColor: 'var(--ns-border)', backgroundColor: 'var(--ns-well)' }}
                >
                  {uploadedPreviewUrl ? (
                    <img
                      src={uploadedPreviewUrl}
                      alt={uploadedName || 'Uploaded preview'}
                      className="max-h-[240px] max-w-full rounded-lg object-contain shadow-md"
                    />
                  ) : (
                    <span className="font-mono-tech text-xs" style={{ color: 'var(--ns-ink-muted)' }}>
                      {copy.watermarkLab.privacyNote}
                    </span>
                  )}
                </div>

                {uploadedName && (
                  <div
                    className="rounded-xl border p-4"
                    style={{
                      borderColor: verifyResult
                        ? 'var(--ns-green)'
                        : verifyNotFound
                          ? 'var(--ns-danger)'
                          : 'var(--ns-border)',
                      backgroundColor: verifyResult ? 'var(--ns-green-soft)' : 'var(--ns-subtle)',
                    }}
                  >
                    <div className="font-mono-tech text-[11px]" style={{ color: 'var(--ns-ink-secondary)' }}>
                      {uploadedName}
                    </div>
                    {verifyResult ? (
                      <>
                        <div className="font-mono-tech mt-1.5 text-base font-bold" style={{ color: 'var(--ns-green)' }}>
                          ✓ {verifyResult.text}
                        </div>
                        <div className="font-mono-tech mt-1 text-[11px]" style={{ color: 'var(--ns-ink-secondary)' }}>
                          CRC-16: PASS · CONFIDENCE: {Math.round(verifyResult.confidence * 100)}% · OFFSET: (
                          {verifyResult.detectedOffset[0]}, {verifyResult.detectedOffset[1]}) · {verifyResult.elapsedMs} ms
                        </div>
                      </>
                    ) : (
                      <div className="mt-1.5 text-xs font-medium" style={{ color: 'var(--ns-danger)' }}>
                        {copy.watermarkLab.statusFailed}
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>
          </div>
        )}
      </div>
    </section>
  );
}

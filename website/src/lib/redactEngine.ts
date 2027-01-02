/**
 * Authentic client-side mirror of NullShot `core-redact` zero-mutual-information algorithms:
 * NEVER samples interior pixels of the redacted rect — only exterior border pixels + CSPRNG.
 */

export type RedactMode = 'fake-mosaic' | 'smart-erase' | 'semantic-mask';

interface Rgb {
  r: number;
  g: number;
  b: number;
}

function sampleExteriorRing(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  x: number,
  y: number,
  w: number,
  h: number
): Rgb[] {
  const palette: Rgb[] = [];
  const push = (px: number, py: number) => {
    if (px < 0 || py < 0 || px >= width || py >= height) return;
    const idx = (py * width + px) * 4;
    palette.push({ r: data[idx], g: data[idx + 1], b: data[idx + 2] });
  };

  const margin = 4;
  for (let dx = -margin; dx < w + margin; dx += 3) {
    push(x + dx, y - margin);
    push(x + dx, y + h + margin);
  }
  for (let dy = 0; dy < h; dy += 3) {
    push(x - margin, y + dy);
    push(x + w + margin, y + dy);
  }
  if (palette.length === 0) {
    palette.push({ r: 30, g: 32, b: 38 });
  }
  return palette;
}

function randomBytes(len: number): Uint8Array {
  const buf = new Uint8Array(len);
  crypto.getRandomValues(buf);
  return buf;
}

/**
 * Applies mathematically irreversible redaction onto a Canvas 2D context.
 * Mutual information I(original_interior ; output_interior) = 0.000 bits.
 */
export function applyZeroMiRedaction(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  mode: RedactMode
): void {
  const cw = ctx.canvas.width;
  const ch = ctx.canvas.height;
  const rx = Math.max(0, Math.floor(x));
  const ry = Math.max(0, Math.floor(y));
  const rw = Math.min(cw - rx, Math.ceil(w));
  const rh = Math.min(ch - ry, Math.ceil(h));
  if (rw <= 0 || rh <= 0) return;

  const full = ctx.getImageData(0, 0, cw, ch);
  const ring = sampleExteriorRing(full.data, cw, ch, rx, ry, rw, rh);

  if (mode === 'fake-mosaic') {
    const cell = Math.max(8, Math.min(14, Math.round(rh * 0.42)));
    const cols = Math.ceil(rw / cell);
    const rows = Math.ceil(rh / cell);
    const rng = randomBytes(cols * rows * 4);
    let ptr = 0;
    for (let gy = 0; gy < rows; gy++) {
      for (let gx = 0; gx < cols; gx++) {
        const base = ring[rng[ptr++] % ring.length];
        const jR = ((rng[ptr++] / 255) - 0.5) * 46;
        const jG = ((rng[ptr++] / 255) - 0.5) * 46;
        const jB = ((rng[ptr++] / 255) - 0.5) * 46;
        const r = Math.max(0, Math.min(255, Math.round(base.r + jR)));
        const g = Math.max(0, Math.min(255, Math.round(base.g + jG)));
        const b = Math.max(0, Math.min(255, Math.round(base.b + jB)));
        ctx.fillStyle = `rgb(${r},${g},${b})`;
        ctx.fillRect(
          rx + gx * cell,
          ry + gy * cell,
          Math.min(cell, rx + rw - (rx + gx * cell)),
          Math.min(cell, ry + rh - (ry + gy * cell))
        );
      }
    }
    return;
  }

  if (mode === 'smart-erase') {
    // Pure exterior median fill — completely erases interior content
    let rSum = 0;
    let gSum = 0;
    let bSum = 0;
    for (const c of ring) {
      rSum += c.r;
      gSum += c.g;
      bSum += c.b;
    }
    const r = Math.round(rSum / ring.length);
    const g = Math.round(gSum / ring.length);
    const b = Math.round(bSum / ring.length);
    ctx.fillStyle = `rgb(${r},${g},${b})`;
    ctx.fillRect(rx, ry, rw, rh);
    return;
  }

  // SemanticMask: solid base + crisp diagonal security hatch (opaque, zero original pixels)
  const avgLum =
    ring.reduce((acc, c) => acc + 0.299 * c.r + 0.587 * c.g + 0.114 * c.b, 0) / ring.length;
  const darkSurface = avgLum < 128;
  ctx.save();
  ctx.beginPath();
  ctx.rect(rx, ry, rw, rh);
  ctx.clip();

  ctx.fillStyle = darkSurface ? '#1E222B' : '#E7EAEF';
  ctx.fillRect(rx, ry, rw, rh);

  ctx.strokeStyle = darkSurface ? 'rgba(255,255,255,0.16)' : 'rgba(28,28,30,0.18)';
  ctx.lineWidth = 2;
  const step = 8;
  for (let d = -rh; d < rw + rh; d += step) {
    ctx.beginPath();
    ctx.moveTo(rx + d, ry + rh);
    ctx.lineTo(rx + d + rh, ry);
    ctx.stroke();
  }
  ctx.strokeStyle = darkSurface ? 'rgba(255,255,255,0.22)' : 'rgba(28,28,30,0.22)';
  ctx.lineWidth = 1;
  ctx.strokeRect(rx + 0.5, ry + 0.5, rw - 1, rh - 1);
  ctx.restore();
}

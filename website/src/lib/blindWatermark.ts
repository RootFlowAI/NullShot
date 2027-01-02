/**
 * Bit-exact TypeScript port of `crates/core-watermark/src/blind.rs`.
 *
 * Uses the exact same FNV-1a + SplitMix64 seed derivation, ChaCha8 block cipher,
 * `rand 0.9` IncreasingUniform shuffle, 8x8 2D-DCT mid-frequency pairs,
 * 128x128 tile layout, and CRC-16/CCITT packet framing.
 *
 * Any PNG/JPEG exported by NullShot desktop (macOS / Windows) can be decoded
 * offline directly in the browser with the user's secret key.
 */

const PACKET_BYTES = 32;
const PACKET_BITS = PACKET_BYTES * 8; // 256
const MAGIC_BYTE = 0xa5;
export const MAX_BLIND_PAYLOAD_BYTES = 28;
const TILE_BLOCKS = 16; // 16x16 blocks = 128x128 px tile

const MID_FREQ_PAIRS: ReadonlyArray<readonly [readonly [number, number], readonly [number, number]]> = [
  [[2, 3], [3, 2]],
  [[1, 4], [4, 1]],
  [[2, 4], [4, 2]],
  [[3, 4], [4, 3]],
];

export interface BlindWatermarkResult {
  text: string;
  confidence: number;
  blocksUsed: number;
  detectedOffset: [number, number];
  crcVerified: boolean;
  elapsedMs: number;
}

// Precomputed 8x8 DCT cosine table: cosT[u][x] = alpha(u) * cos((2x + 1) * u * pi / 16)
const COS_T: Float32Array[] = (() => {
  const table: Float32Array[] = [];
  for (let u = 0; u < 8; u++) {
    const row = new Float32Array(8);
    const alpha = u === 0 ? Math.sqrt(1 / 8) : Math.sqrt(2 / 8);
    for (let x = 0; x < 8; x++) {
      row[x] = Math.fround(alpha * Math.cos(((2 * x + 1) * u * Math.PI) / 16));
    }
    table.push(row);
  }
  return table;
})();

function rotl32(v: number, n: number): number {
  return ((v << n) | (v >>> (32 - n))) >>> 0;
}

function quarterRound(s: Uint32Array, a: number, b: number, c: number, d: number): void {
  s[a] = (s[a] + s[b]) >>> 0; s[d] = rotl32(s[d] ^ s[a], 16);
  s[c] = (s[c] + s[d]) >>> 0; s[b] = rotl32(s[b] ^ s[c], 12);
  s[a] = (s[a] + s[b]) >>> 0; s[d] = rotl32(s[d] ^ s[a], 8);
  s[c] = (s[c] + s[d]) >>> 0; s[b] = rotl32(s[b] ^ s[c], 7);
}

/**
 * Matches `rand_chacha::ChaCha8Rng` (RFC 8439 / rand_chacha 0.9: 4-block buffered stream,
 * 64-bit little-endian counter at words 12..13, 64-bit stream/nonce 0 at words 14..15).
 */
class ChaCha8Rng {
  private readonly keyWords = new Uint32Array(8);
  private counter = 0n;
  private buffer = new Uint32Array(16);
  private index = 16;

  constructor(seed: Uint8Array) {
    const dv = new DataView(seed.buffer, seed.byteOffset, seed.byteLength);
    for (let i = 0; i < 8; i++) {
      this.keyWords[i] = dv.getUint32(i * 4, true);
    }
  }

  private refill(): void {
    const state = new Uint32Array(16);
    state[0] = 0x61707865;
    state[1] = 0x3320646e;
    state[2] = 0x79622d32;
    state[3] = 0x6b206574;
    for (let i = 0; i < 8; i++) {
      state[4 + i] = this.keyWords[i];
    }
    state[12] = Number(this.counter & 0xffffffffn) >>> 0;
    state[13] = Number((this.counter >> 32n) & 0xffffffffn) >>> 0;
    state[14] = 0;
    state[15] = 0;
    this.counter += 1n;

    const working = new Uint32Array(state);
    // ChaCha8 = 4 double-rounds (8 rounds)
    for (let r = 0; r < 4; r++) {
      quarterRound(working, 0, 4, 8, 12);
      quarterRound(working, 1, 5, 9, 13);
      quarterRound(working, 2, 6, 10, 14);
      quarterRound(working, 3, 7, 11, 15);
      quarterRound(working, 0, 5, 10, 15);
      quarterRound(working, 1, 6, 11, 12);
      quarterRound(working, 2, 7, 8, 13);
      quarterRound(working, 3, 4, 9, 14);
    }
    for (let i = 0; i < 16; i++) {
      this.buffer[i] = (working[i] + state[i]) >>> 0;
    }
    this.index = 0;
  }

  nextU32(): number {
    if (this.index >= 16) {
      this.refill();
    }
    return this.buffer[this.index++];
  }

  fillBytes(out: Uint8Array): void {
    let pos = 0;
    while (pos < out.length) {
      const w = this.nextU32();
      const rem = out.length - pos;
      if (rem >= 4) {
        out[pos] = w & 0xff;
        out[pos + 1] = (w >>> 8) & 0xff;
        out[pos + 2] = (w >>> 16) & 0xff;
        out[pos + 3] = (w >>> 24) & 0xff;
        pos += 4;
      } else {
        for (let b = 0; b < rem; b++) {
          out[pos + b] = (w >>> (b * 8)) & 0xff;
        }
        pos += rem;
      }
    }
  }

  /** Matches `rand 0.9` `UniformInt::<u32>::sample_single(0, bound)` (Lemire/Canon default). */
  randomRangeU32(bound: number): number {
    const range = bound >>> 0;
    if (range <= 1) return 0;
    const x1 = BigInt(this.nextU32());
    const r = BigInt(range);
    const prod1 = x1 * r;
    let result = Number(prod1 >> 32n) >>> 0;
    const loOrder = Number(prod1 & 0xffffffffn) >>> 0;
    const negRange = (0x100000000 - range) >>> 0;
    if (loOrder > negRange) {
      const x2 = BigInt(this.nextU32());
      const newHi = Number((x2 * r) >> 32n) >>> 0;
      if (loOrder + newHi >= 0x100000000) {
        result = (result + 1) >>> 0;
      }
    }
    return result;
  }
}

function calculateBoundU32(m: number): [number, number] {
  let product = m >>> 0;
  let current = (m + 1) >>> 0;
  while (true) {
    const next = product * current;
    if (next <= 0xffffffff) {
      product = next >>> 0;
      current += 1;
    } else {
      return [product, current - m];
    }
  }
}

/** Exact match of `rand 0.9` `SliceRandom::shuffle` (`IncreasingUniform`). */
function rustRand09Shuffle(arr: Uint16Array, rng: ChaCha8Rng): void {
  let n = 0;
  let chunk = 0;
  let chunkRemaining = 1; // n == 0

  for (let i = 0; i < arr.length; i++) {
    const nextN = n + 1;
    let nextChunkRemaining: number;
    if (chunkRemaining > 0) {
      nextChunkRemaining = chunkRemaining - 1;
    } else {
      const [bound, remaining] = calculateBoundU32(nextN);
      chunk = rng.randomRangeU32(bound);
      nextChunkRemaining = remaining - 1;
    }

    let index: number;
    if (nextChunkRemaining === 0) {
      index = chunk;
    } else {
      index = chunk % nextN;
      chunk = Math.floor(chunk / nextN);
    }

    chunkRemaining = nextChunkRemaining;
    n = nextN;

    const tmp = arr[i];
    arr[i] = arr[index];
    arr[index] = tmp;
  }
}

function crc16Ccitt(data: Uint8Array, len: number): number {
  let crc = 0xffff;
  for (let i = 0; i < len; i++) {
    crc ^= data[i] << 8;
    for (let b = 0; b < 8; b++) {
      if ((crc & 0x8000) !== 0) {
        crc = ((crc << 1) ^ 0x1021) & 0xffff;
      } else {
        crc = (crc << 1) & 0xffff;
      }
    }
  }
  return crc;
}

const MASK64 = 0xffffffffffffffffn;

function deriveKeySchedule(secretKey: string): {
  perm: Uint16Array;
  mask: Uint8Array;
  pairIdx: number;
} {
  const keyBytes = new TextEncoder().encode(secretKey);
  let hash = 0xcbf29ce484222325n;
  for (let i = 0; i < keyBytes.length; i++) {
    hash ^= BigInt(keyBytes[i]);
    hash = (hash * 0x100000001b3n) & MASK64;
  }

  const seed = new Uint8Array(32);
  const dv = new DataView(seed.buffer);
  for (let i = 0; i < 4; i++) {
    hash ^= (BigInt(i) * 0x9e3779b97f4a7c15n) & MASK64;
    hash = (hash * 0xbf58476d1ce4e5b9n) & MASK64;
    hash ^= hash >> 30n;
    dv.setBigUint64(i * 8, hash, true);
  }

  const rng = new ChaCha8Rng(seed);
  const perm = new Uint16Array(PACKET_BITS);
  for (let i = 0; i < PACKET_BITS; i++) perm[i] = i;
  rustRand09Shuffle(perm, rng);

  const tmp = new Uint8Array(40);
  rng.fillBytes(tmp);
  const mask = new Uint8Array(PACKET_BITS);
  for (let i = 0; i < PACKET_BITS; i++) {
    mask[i] = (tmp[i >> 3] >> (i & 7)) & 1;
  }
  const pairIdx = tmp[39] % MID_FREQ_PAIRS.length;
  return { perm, mask, pairIdx };
}

function encodePacket(payload: string): Uint8Array {
  const encoder = new TextEncoder();
  let bytes = encoder.encode(payload);
  if (bytes.length > MAX_BLIND_PAYLOAD_BYTES) {
    // Clean UTF-8 boundary trim
    let end = MAX_BLIND_PAYLOAD_BYTES;
    while (end > 0 && (bytes[end] & 0xc0) === 0x80) end--;
    bytes = bytes.slice(0, end);
  }
  const pkt = new Uint8Array(PACKET_BYTES);
  pkt[0] = MAGIC_BYTE;
  pkt[1] = bytes.length;
  pkt.set(bytes, 2);
  const crc = crc16Ccitt(pkt, 30);
  pkt[30] = (crc >> 8) & 0xff;
  pkt[31] = crc & 0xff;
  return pkt;
}

function decodePacket(pkt: Uint8Array): string | null {
  if (pkt[0] !== MAGIC_BYTE) return null;
  const len = pkt[1];
  if (len === 0 || len > MAX_BLIND_PAYLOAD_BYTES) return null;
  const expectedCrc = (pkt[30] << 8) | pkt[31];
  if (expectedCrc !== crc16Ccitt(pkt, 30)) return null;
  for (let i = 2 + len; i < 30; i++) {
    if (pkt[i] !== 0) return null;
  }
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(pkt.subarray(2, 2 + len));
  } catch {
    return null;
  }
}

function dct2_8x8(block: Float32Array, tmp: Float32Array, out: Float32Array): void {
  for (let y = 0; y < 8; y++) {
    const rowOff = y * 8;
    for (let u = 0; u < 8; u++) {
      const cu = COS_T[u];
      let sum = 0;
      for (let x = 0; x < 8; x++) {
        sum += block[rowOff + x] * cu[x];
      }
      tmp[rowOff + u] = sum;
    }
  }
  for (let v = 0; v < 8; v++) {
    const cv = COS_T[v];
    const vOff = v * 8;
    for (let u = 0; u < 8; u++) {
      let sum = 0;
      for (let y = 0; y < 8; y++) {
        sum += tmp[y * 8 + u] * cv[y];
      }
      out[vOff + u] = sum;
    }
  }
}

function idct2_8x8(coeff: Float32Array, tmp: Float32Array, out: Float32Array): void {
  for (let v = 0; v < 8; v++) {
    const vOff = v * 8;
    for (let x = 0; x < 8; x++) {
      let sum = 0;
      for (let u = 0; u < 8; u++) {
        sum += coeff[vOff + u] * COS_T[u][x];
      }
      tmp[vOff + x] = sum;
    }
  }
  for (let y = 0; y < 8; y++) {
    const yOff = y * 8;
    for (let x = 0; x < 8; x++) {
      let sum = 0;
      for (let v = 0; v < 8; v++) {
        sum += tmp[v * 8 + x] * COS_T[v][y];
      }
      out[yOff + x] = sum;
    }
  }
}

function dctCoeffAt(
  pixels: Uint8ClampedArray,
  stride: number,
  baseX: number,
  baseY: number,
  v: number,
  u: number
): number {
  const cu = COS_T[u];
  const cv = COS_T[v];
  let total = 0;
  for (let ly = 0; ly < 8; ly++) {
    const rowOff = (baseY + ly) * stride + baseX * 4;
    let rowSum = 0;
    for (let lx = 0; lx < 8; lx++) {
      const p = rowOff + lx * 4;
      const yVal = 0.299 * pixels[p] + 0.587 * pixels[p + 1] + 0.114 * pixels[p + 2];
      rowSum += yVal * cu[lx];
    }
    total += rowSum * cv[ly];
  }
  return total;
}

export function embedBlindWatermark(
  imageData: ImageData,
  payload: string,
  secretKey: string,
  strength = 20.0
): boolean {
  const { width, height, data } = imageData;
  const bxCount = Math.floor(width / 8);
  const byCount = Math.floor(height / 8);
  if (bxCount * byCount < PACKET_BITS) return false;

  const pkt = encodePacket(payload);
  const { perm, mask, pairIdx } = deriveKeySchedule(secretKey);
  const [[v1, u1], [v2, u2]] = MID_FREQ_PAIRS[pairIdx];
  const margin = Math.max(8, Math.min(48, strength));
  const useTileGrid = bxCount >= TILE_BLOCKS && byCount >= TILE_BLOCKS;
  const stride = width * 4;

  const yBlock = new Float32Array(64);
  const tmp = new Float32Array(64);
  const dct = new Float32Array(64);
  const newY = new Float32Array(64);

  for (let by = 0; by < byCount; by++) {
    for (let bx = 0; bx < bxCount; bx++) {
      const slot = useTileGrid
        ? (by % TILE_BLOCKS) * TILE_BLOCKS + (bx % TILE_BLOCKS)
        : (by * bxCount + bx) % PACKET_BITS;
      const bitIdx = perm[slot];
      const rawBit = (pkt[bitIdx >> 3] >> (7 - (bitIdx & 7))) & 1;
      const bit = rawBit ^ mask[bitIdx];

      const baseY = by * 8;
      const baseX = bx * 8;
      for (let ly = 0; ly < 8; ly++) {
        const rowOff = (baseY + ly) * stride + baseX * 4;
        const bOff = ly * 8;
        for (let lx = 0; lx < 8; lx++) {
          const p = rowOff + lx * 4;
          yBlock[bOff + lx] = 0.299 * data[p] + 0.587 * data[p + 1] + 0.114 * data[p + 2];
        }
      }

      dct2_8x8(yBlock, tmp, dct);
      const i1 = v1 * 8 + u1;
      const i2 = v2 * 8 + u2;
      const c1 = dct[i1];
      const c2 = dct[i2];
      const diff = c1 - c2;

      let delta = 0;
      if (bit === 1) {
        if (diff < margin) delta = margin - diff;
      } else {
        if (diff > -margin) delta = -margin - diff;
      }

      if (Math.abs(delta) > 0.01) {
        dct[i1] = c1 + delta * 0.5;
        dct[i2] = c2 - delta * 0.5;
        idct2_8x8(dct, tmp, newY);

        for (let ly = 0; ly < 8; ly++) {
          const rowOff = (baseY + ly) * stride + baseX * 4;
          const bOff = ly * 8;
          for (let lx = 0; lx < 8; lx++) {
            const p = rowOff + lx * 4;
            const dy = newY[bOff + lx] - yBlock[bOff + lx];
            data[p] = Math.max(0, Math.min(255, Math.round(data[p] + dy)));
            data[p + 1] = Math.max(0, Math.min(255, Math.round(data[p + 1] + dy)));
            data[p + 2] = Math.max(0, Math.min(255, Math.round(data[p + 2] + dy)));
          }
        }
      }
    }
  }
  return true;
}

function computeDiffGrid(
  pixels: Uint8ClampedArray,
  width: number,
  height: number,
  ox: number,
  oy: number,
  v1: number,
  u1: number,
  v2: number,
  u2: number
): { bxCount: number; byCount: number; diffs: Float32Array } {
  const bxCount = Math.floor(Math.max(0, width - ox) / 8);
  const byCount = Math.floor(Math.max(0, height - oy) / 8);
  if (bxCount === 0 || byCount === 0) {
    return { bxCount: 0, byCount: 0, diffs: new Float32Array(0) };
  }
  const stride = width * 4;
  const diffs = new Float32Array(bxCount * byCount);
  for (let by = 0; by < byCount; by++) {
    const baseY = oy + by * 8;
    const rowOff = by * bxCount;
    for (let bx = 0; bx < bxCount; bx++) {
      const baseX = ox + bx * 8;
      const c1 = dctCoeffAt(pixels, stride, baseX, baseY, v1, u1);
      const c2 = dctCoeffAt(pixels, stride, baseX, baseY, v2, u2);
      const d = c1 - c2;
      diffs[rowOff + bx] = d < -32 ? -32 : d > 32 ? 32 : d;
    }
  }
  return { bxCount, byCount, diffs };
}

function tryDecodePhase(
  diffs: Float32Array,
  bxCount: number,
  byCount: number,
  phaseX: number,
  phaseY: number,
  perm: Uint16Array,
  mask: Uint8Array,
  useTileGrid: boolean
): { text: string; confidence: number; blocksUsed: number } | null {
  const votes = new Float32Array(PACKET_BITS);
  const counts = new Uint32Array(PACKET_BITS);

  for (let by = 0; by < byCount; by++) {
    const ty = (by + phaseY) % TILE_BLOCKS;
    const rowOff = by * bxCount;
    for (let bx = 0; bx < bxCount; bx++) {
      const slot = useTileGrid
        ? ty * TILE_BLOCKS + ((bx + phaseX) % TILE_BLOCKS)
        : (by * bxCount + bx) % PACKET_BITS;
      const bitIdx = perm[slot];
      votes[bitIdx] += diffs[rowOff + bx];
      counts[bitIdx] += 1;
    }
  }

  const pkt = new Uint8Array(PACKET_BYTES);
  let marginSum = 0;
  for (let bitIdx = 0; bitIdx < PACKET_BITS; bitIdx++) {
    const cnt = counts[bitIdx];
    if (cnt === 0) return null;
    const avg = votes[bitIdx] / cnt;
    marginSum += Math.abs(avg);
    const bit = (avg >= 0 ? 1 : 0) ^ mask[bitIdx];
    if (bit === 1) {
      pkt[bitIdx >> 3] |= 1 << (7 - (bitIdx & 7));
    }
  }

  const text = decodePacket(pkt);
  if (!text) return null;
  const avgMargin = marginSum / PACKET_BITS;
  const confidence = Math.max(0.15, Math.min(0.999, avgMargin / 14.0));
  return { text, confidence, blocksUsed: bxCount * byCount };
}

export function extractBlindWatermark(
  imageData: ImageData,
  secretKey: string
): BlindWatermarkResult | null {
  const t0 = performance.now();
  const { width, height, data } = imageData;
  const { perm, mask, pairIdx } = deriveKeySchedule(secretKey);
  const [[v1, u1], [v2, u2]] = MID_FREQ_PAIRS[pairIdx];

  const g0 = computeDiffGrid(data, width, height, 0, 0, v1, u1, v2, u2);
  if (g0.bxCount * g0.byCount < PACKET_BITS) return null;
  const useTileGrid = g0.bxCount >= TILE_BLOCKS && g0.byCount >= TILE_BLOCKS;

  // 1. Fast path (0, 0)
  const fast = tryDecodePhase(g0.diffs, g0.bxCount, g0.byCount, 0, 0, perm, mask, useTileGrid);
  if (fast) {
    return {
      ...fast,
      detectedOffset: [0, 0],
      crcVerified: true,
      elapsedMs: Math.round(performance.now() - t0),
    };
  }
  if (!useTileGrid) return null;

  // 2. 16x16 tile phases at (ox=0, oy=0)
  for (let py = 0; py < TILE_BLOCKS; py++) {
    for (let px = 0; px < TILE_BLOCKS; px++) {
      if (px === 0 && py === 0) continue;
      const res = tryDecodePhase(g0.diffs, g0.bxCount, g0.byCount, px, py, perm, mask, true);
      if (res) {
        return {
          ...res,
          detectedOffset: [px * 8, py * 8],
          crcVerified: true,
          elapsedMs: Math.round(performance.now() - t0),
        };
      }
    }
  }

  // 3. Full arbitrary-crop recovery on center <= 512x512 window
  let sData = data;
  let sW = width;
  let sH = height;
  if (width > 512 || height > 512) {
    sW = Math.min(width, 512);
    sH = Math.min(height, 512);
    const sx = Math.floor((width - sW) / 2);
    const sy = Math.floor((height - sH) / 2);
    sData = new Uint8ClampedArray(sW * sH * 4);
    for (let y = 0; y < sH; y++) {
      const srcStart = ((sy + y) * width + sx) * 4;
      sData.set(data.subarray(srcStart, srcStart + sW * 4), y * sW * 4);
    }
  }

  for (let oy = 0; oy < 8; oy++) {
    for (let ox = 0; ox < 8; ox++) {
      if (ox === 0 && oy === 0) continue;
      const g = computeDiffGrid(sData, sW, sH, ox, oy, v1, u1, v2, u2);
      if (g.bxCount < TILE_BLOCKS || g.byCount < TILE_BLOCKS) continue;
      for (let py = 0; py < TILE_BLOCKS; py++) {
        for (let px = 0; px < TILE_BLOCKS; px++) {
          const res = tryDecodePhase(g.diffs, g.bxCount, g.byCount, px, py, perm, mask, true);
          if (res) {
            return {
              ...res,
              detectedOffset: [ox + px * 8, oy + py * 8],
              crcVerified: true,
              elapsedMs: Math.round(performance.now() - t0),
            };
          }
        }
      }
    }
  }

  return null;
}

export function computePsnrDb(a: Uint8ClampedArray, b: Uint8ClampedArray): number {
  if (a.length !== b.length || a.length === 0) return 0;
  let mse = 0;
  const rgbCount = (a.length / 4) * 3;
  for (let i = 0; i < a.length; i += 4) {
    const dr = a[i] - b[i];
    const dg = a[i + 1] - b[i + 1];
    const db = a[i + 2] - b[i + 2];
    mse += dr * dr + dg * dg + db * db;
  }
  mse /= rgbCount;
  if (mse < 1e-9) return 100;
  return 10 * Math.log10((255 * 255) / mse);
}

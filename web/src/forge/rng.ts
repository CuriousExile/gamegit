/** Deterministic randomness: seeded PRNG, value noise, fractal noise and ordered dithering. */

export type Rng = () => number;

/** mulberry32-style PRNG, uniform in [0, 1). */
export function rng(seed: number): Rng {
  let s = Math.imul(seed | 0, 2654435761) >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) | 0;
    let t = Math.imul(s ^ (s >>> 15), 1 | s);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export type Noise2 = (x: number, y: number) => number;

/** Smooth 2D value noise in [0, 1]. */
export function noise2(seed: number): Noise2 {
  const r = rng(seed + 17);
  const perm = new Uint8Array(512);
  const vals = new Float32Array(256);
  for (let i = 0; i < 256; i++) {
    perm[i] = i;
    vals[i] = r();
  }
  for (let i = 255; i > 0; i--) {
    const j = Math.floor(r() * (i + 1));
    const t = perm[i];
    perm[i] = perm[j];
    perm[j] = t;
  }
  for (let i = 0; i < 256; i++) perm[i + 256] = perm[i];
  const h = (x: number, y: number) => vals[perm[(perm[x & 255] + y) & 255]];
  const sm = (t: number) => t * t * (3 - 2 * t);
  return (x, y) => {
    const xi = Math.floor(x);
    const yi = Math.floor(y);
    const u = sm(x - xi);
    const v = sm(y - yi);
    const a = h(xi, yi);
    const b = h(xi + 1, yi);
    const c = h(xi, yi + 1);
    const d = h(xi + 1, yi + 1);
    return a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v;
  };
}

/** Fractal Brownian motion over `n`, normalised to [0, 1]. */
export function fbm(n: Noise2, x: number, y: number, octaves = 4): number {
  let s = 0;
  let a = 0.5;
  let f = 1;
  let t = 0;
  for (let i = 0; i < octaves; i++) {
    s += a * n(x * f, y * f);
    t += a;
    a *= 0.5;
    f *= 2.03;
  }
  return s / t;
}

const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

export type Rgb = readonly [number, number, number];

/** Quantise `v` (≈0..1) onto a palette with 4×4 ordered dithering — the pixel-art look. */
export function quant(v: number, pal: readonly Rgb[], x: number, y: number, dither = 0.9): Rgb {
  const t = (BAYER[(y & 3) * 4 + (x & 3)] + 0.5) / 16 - 0.5;
  const i = Math.floor(v * pal.length + t * dither);
  return pal[Math.max(0, Math.min(pal.length - 1, i))];
}

/** FNV-1a 32-bit hash, used to derive stable seeds from entity keys like `quest:12`. */
export function seedFrom(key: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < key.length; i++) {
    h ^= key.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

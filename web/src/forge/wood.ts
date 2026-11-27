import { BRASS, IRON, OUTLINE, RUST, WOODS, WOODS_DARK } from './palettes';
import { bounded, Px, rivet } from './px';
import { fbm, noise2, quant, rng, type Rgb } from './rng';

export interface Plank {
  pal: readonly Rgb[];
  val(u: number, v: number): number;
}

/** One board: own wood type, tone, grain frequency and knots the grain bends around. */
export function makePlank(seed: number, len: number, wid: number, dark = false): Plank {
  const r = rng(seed);
  const n = noise2(seed);
  const set = dark ? WOODS_DARK : WOODS;
  const pal = set[Math.floor(r() * set.length)];
  const bo = (r() - 0.5) * 0.24;
  const freq = 0.7 + r() * 0.7;
  const ph = r() * 10;
  const knots: { u: number; v: number; r: number }[] = [];
  const kc = Math.floor(r() * (len / 45 + 1.3));
  for (let i = 0; i < kc; i++) knots.push({ u: r() * len, v: wid * (0.15 + r() * 0.7), r: 1 + r() * Math.max(1.2, wid * 0.2) });
  return {
    pal,
    val(u, v) {
      let warp = fbm(n, u * 0.022, v * 0.1 + ph, 3) * 11;
      let dk = 0;
      for (const k of knots) {
        const d = Math.hypot((u - k.u) / (k.r * 2.6), (v - k.v) / k.r);
        if (d < 2.2) warp += (2.2 - d) * 3.5 * (v > k.v ? 1 : -1);
        if (d < 0.6) dk -= 0.45 * (1 - d / 0.6) + 0.08;
      }
      const g = Math.sin((v * freq + warp) * 1.15);
      return 0.5 + g * 0.17 + (fbm(n, u * 0.012 + 40, v * 0.22, 3) - 0.5) * 0.55 + (fbm(n, u * 0.15, v * 0.15 + 9, 2) - 0.5) * 0.12 + bo + dk;
    },
  };
}

export interface WoodOpts {
  dir?: 'h' | 'v';
  plank?: number;
  dark?: boolean;
  nails?: boolean;
  lift?: number;
}

/** Planked surface: planks of varying width, butt joints, seams, optional nails. */
export function drawWood(px: Px, seed: number, o: WoodOpts): void {
  const r = rng(seed);
  const dir = o.dir ?? 'h';
  const L = dir === 'h' ? px.w : px.h;
  const C = dir === 'h' ? px.h : px.w;
  const base = o.plank ?? 10;
  let c = 0;
  let idx = 0;
  while (c < C) {
    let pw = Math.max(5, Math.round(base * (0.65 + r() * 0.7)));
    if (C - c - pw < 5) pw = C - c;
    const joints = [0];
    if (L > 70 && r() < 0.75) {
      let j = Math.floor(L * (0.15 + r() * 0.3));
      while (j < L - 25) {
        joints.push(j);
        j += Math.floor(35 + r() * L * 0.5);
      }
    }
    joints.push(L);
    for (let si = 0; si < joints.length - 1; si++) {
      const a = joints[si];
      const b = joints[si + 1];
      const pk = makePlank(seed * 31 + idx * 977 + si * 131, b - a, pw, o.dark);
      for (let u = a; u < b; u++)
        for (let v = 0; v < pw; v++) {
          const x = dir === 'h' ? u : c + v;
          const y = dir === 'h' ? c + v : u;
          let val = pk.val(u - a, v) + (o.lift ?? 0);
          if (v === 0) val += 0.28;
          if (v === 1) val += 0.08;
          if (v === pw - 1) val = -1;
          if (v === pw - 2) val -= 0.15;
          if (u === a && a > 0) val = -1;
          if (u === a + 1 && a > 0) val += 0.22;
          if (u === b - 1 && b < L) val -= 0.2;
          px.set(x, y, quant(val, pk.pal, x, y));
        }
      if (o.nails && pw >= 7)
        for (const nu of [a + 3, b - 5])
          for (const nv of [2, pw - 4]) rivet(px, dir === 'h' ? nu : c + nv, dir === 'h' ? c + nv : nu, IRON);
    }
    c += pw;
    idx++;
  }
}

export function wood(px: Px, seed: number, o: WoodOpts): void {
  drawWood(px, seed, o);
  for (let x = 0; x < px.w; x++) {
    px.set(x, 0, OUTLINE);
    px.set(x, px.h - 1, OUTLINE);
  }
  for (let y = 0; y < px.h; y++) {
    px.set(0, y, OUTLINE);
    px.set(px.w - 1, y, OUTLINE);
  }
}

/** Four separate mitred boards around a transparent centre, `t` art px thick. */
export function woodframe(px: Px, seed: number, t = 8): void {
  const { w, h } = px;
  const boards = [0, 1, 2, 3].map((i) => makePlank(seed * 13 + i * 101, i < 2 ? w : h, t));
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const d = [y, h - 1 - y, x, w - 1 - x];
      const m = Math.min(...d);
      if (m >= t) continue;
      if (m === 0 || m === t - 1) {
        px.set(x, y, OUTLINE);
        continue;
      }
      const b = d.indexOf(m);
      const sorted = [...d].sort((p, q) => p - q);
      const pk = boards[b];
      let v = pk.val(b < 2 ? x : y, m);
      if (sorted[0] === sorted[1]) v = -1;
      if (m === 1) v += b === 0 || b === 2 ? 0.3 : -0.05;
      if (m >= t - 3) v -= (m - (t - 4)) * 0.13;
      px.set(x, y, quant(v, pk.pal, x, y));
    }
}

const cutCorners = (w: number, h: number) => (x: number, y: number) =>
  !(x + y < 2 || w - 1 - x + y < 2 || x + h - 1 - y < 2 || w - 1 - x + h - 1 - y < 2);

/** Wooden plank button/plaque with two iron bands. */
export function woodbtn(px: Px, seed: number, lift = 0.14): void {
  const { w, h } = px;
  const r = rng(seed);
  drawWood(px, seed, { dir: 'h', plank: h, lift });
  const S = bounded(px, cutCorners(w, h));
  const bands = [3, w - 6];
  const n = noise2(seed + 5);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      if (!S(x, y)) {
        px.clear(x, y);
        continue;
      }
      if (!S(x - 1, y) || !S(x + 1, y) || !S(x, y - 1) || !S(x, y + 1)) {
        px.set(x, y, OUTLINE);
        continue;
      }
      for (const b of bands)
        if (x >= b && x < b + 3) {
          const v = 0.5 + (fbm(n, x * 0.3, y * 0.3, 2) - 0.5) * 0.4 + (x === b ? 0.25 : x === b + 2 ? -0.25 : 0);
          if (r() < 0.05) px.set(x, y, RUST[Math.floor(r() * 3)]);
          else px.set(x, y, quant(v, IRON, x, y));
        }
    }
  for (const b of bands) rivet(px, b, (h >> 1) - 1, IRON);
}

/** Scroll rod: wooden cylinder with brass end caps. */
export function rod(px: Px, seed: number): void {
  const { w, h } = px;
  const pk = makePlank(seed, w, h);
  const rr = h / 2;
  const S = bounded(px, (x, y) => {
    const dx = x < rr ? rr - 0.5 - x : x > w - rr - 0.5 ? x - (w - rr - 0.5) : 0;
    const dy = y + 0.5 - h / 2;
    return dx * dx * 1.6 + dy * dy <= rr * rr;
  });
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      if (!S(x, y)) continue;
      if (!S(x - 1, y) || !S(x + 1, y) || !S(x, y - 1) || !S(x, y + 1)) {
        px.set(x, y, OUTLINE);
        continue;
      }
      const cyl = (0.5 - (y + 0.5) / h) * 0.7;
      if (x < 5 || x > w - 6) px.set(x, y, quant(0.55 + cyl * 1.3, BRASS, x, y));
      else px.set(x, y, quant(pk.val(x, y * 2) + cyl, pk.pal, x, y));
    }
}

export { cutCorners };

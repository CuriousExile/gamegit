import { OUTLINE, PARCH } from './palettes';
import { bounded, Px } from './px';
import { fbm, noise2, quant, rng } from './rng';

/** Aged parchment: blotches, darker edges, stains, specks; optionally torn edges. */
export function parchment(px: Px, seed: number, torn = false): void {
  const r = rng(seed);
  const n = noise2(seed);
  const { w, h } = px;
  const amp = torn ? 4.5 : 1.6;
  const stains: { x: number; y: number; r: number }[] = [];
  for (let i = 0; i < 1 + r() * 3; i++) stains.push({ x: r() * w, y: r() * h, r: 3 + r() * Math.min(w, h) * 0.25 });
  const tears: { side: number; p: number; d: number; wd: number }[] = [];
  if (torn) for (let i = 0; i < r() * 2.2; i++) tears.push({ side: Math.floor(r() * 4), p: r(), d: 2 + r() * 5, wd: 2 + r() * 4 });
  const shape = (x: number, y: number) => {
    const de = Math.min(x, y, w - 1 - x, h - 1 - y);
    const t = fbm(n, x * 0.13, y * 0.13, 3) * amp;
    for (const T of tears) {
      const pos = T.side < 2 ? x / w : y / h;
      const edge = [y, h - 1 - y, x, w - 1 - x][T.side];
      const k = 1 - (Math.abs(pos - T.p) * w) / T.wd / 8;
      if (k > 0 && edge < T.d * k * 2) return false;
    }
    return de >= t - 0.4;
  };
  const S = bounded(px, shape);
  const out = (x: number, y: number) => !S(x, y);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      if (!S(x, y)) continue;
      if (out(x - 1, y) || out(x + 1, y) || out(x, y - 1) || out(x, y + 1)) {
        px.set(x, y, OUTLINE);
        continue;
      }
      let de = 99;
      for (let k = 1; k < 9; k++)
        if (out(x - k, y) || out(x + k, y) || out(x, y - k) || out(x, y + k)) {
          de = k;
          break;
        }
      let v = 0.66 + (fbm(n, x * 0.025, y * 0.025, 4) - 0.5) * 0.6 + (fbm(n, x * 0.18 + 99, y * 0.18, 2) - 0.5) * 0.14;
      if (de < 8) v -= ((8 - de) / 8) * 0.42;
      for (const c of stains) {
        const d = Math.hypot(x - c.x, y - c.y);
        if (Math.abs(d - c.r) < 1) v -= 0.16;
        else if (d < c.r) v -= 0.05;
      }
      if (r() < 0.004) v -= 0.35;
      if (r() < 0.003) v += 0.2;
      px.set(x, y, quant(v, PARCH, x, y));
    }
}

import { BRASS, IRON, OUTLINE, OUTLINE_IRON, RUST } from './palettes';
import { bounded, paint, Px, rivet } from './px';
import { fbm, noise2, rng, type Rgb } from './rng';
import { cutCorners } from './wood';

/** Brass plate: banded metal sheen, scratches, dents, rivets. */
export function brass(px: Px, seed: number): void {
  const n = noise2(seed);
  const r = rng(seed);
  const { w, h } = px;
  const scratches: { x: number; y: number; k: number; l: number }[] = [];
  for (let i = 0; i < 3 + r() * 4; i++) scratches.push({ x: r() * w, y: r() * h, k: (r() - 0.5) * 0.9, l: 3 + r() * 12 });
  const dents: { x: number; y: number }[] = [];
  for (let i = 0; i < r() * 3; i++) dents.push({ x: r() * w, y: r() * h });
  paint(
    px,
    cutCorners(w, h),
    (x, y) => {
      let v = 0.52 + 0.24 * Math.sin((y / h) * 3.3 + 0.35) + (fbm(n, x * 0.05, y * 0.3, 3) - 0.5) * 0.35;
      for (const c of scratches) if (x >= c.x && x < c.x + c.l && Math.abs(y - c.y - (x - c.x) * c.k) < 0.5) v += 0.25;
      for (const d of dents) if (Math.hypot(x - d.x, y - d.y) < 1.6) v -= 0.2;
      return v;
    },
    BRASS,
    { outline: OUTLINE, bevel: 0.32 },
  );
  if (w > 14) {
    rivet(px, 3, (h >> 1) - 1, BRASS);
    rivet(px, w - 6, (h >> 1) - 1, BRASS);
  }
}

/** Plain dark iron plate (e.g. a toggle slot). */
export function iron(px: Px, seed: number): void {
  const n = noise2(seed);
  paint(px, () => true, (x, y) => 0.3 + (fbm(n, x * 0.2, y * 0.2, 2) - 0.5) * 0.4, IRON, { outline: OUTLINE_IRON, bevel: -0.25 });
}

/** Riveted iron frame `t` art px thick with rust patches; transparent centre. */
export function ironframe(px: Px, seed: number, t = 4): void {
  const { w, h } = px;
  const n = noise2(seed);
  const r = rng(seed);
  paint(px, (x, y) => Math.min(x, y, w - 1 - x, h - 1 - y) < t, (x, y) => 0.5 + (fbm(n, x * 0.08, y * 0.08, 3) - 0.5) * 0.55, IRON, {
    outline: OUTLINE_IRON,
    bevel: 0.3,
  });
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const m = Math.min(x, y, w - 1 - x, h - 1 - y);
      if (m > 0 && m < t - 1 && fbm(n, x * 0.2 + 40, y * 0.2, 2) > 0.68 && r() < 0.7) px.set(x, y, RUST[Math.floor(r() * 3)]);
    }
  const c = Math.floor(t / 2) - 1;
  for (let x = 8; x < w - 8; x += 14) {
    rivet(px, x, c, IRON);
    rivet(px, x, h - 1 - c - 2, IRON);
  }
  for (let y = 8; y < h - 8; y += 14) {
    rivet(px, c, y, IRON);
    rivet(px, w - 1 - c - 2, y, IRON);
  }
}

function shield(px: Px, seed: number, pal: readonly Rgb[], rim: boolean): void {
  const { w, h } = px;
  const n = noise2(seed);
  const k = h * 0.5;
  const S = paint(
    px,
    (x, y) => {
      if (y < k) return !(x + y < 2 || w - 1 - x + y < 2);
      const t = (y - k) / (h - k);
      return Math.abs(x + 0.5 - w / 2) <= (w / 2) * (1 - Math.pow(t, 1.6));
    },
    (x, y) => 0.5 - ((x + y) / (w + h)) * 0.35 + (fbm(n, x * 0.2, y * 0.2, 2) - 0.5) * 0.3,
    pal,
    { outline: OUTLINE_IRON, bevel: 0.3 },
  );
  if (!rim) return;
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      if (!S(x, y)) continue;
      const e3 = !S(x - 3, y) || !S(x + 3, y) || !S(x, y - 3) || !S(x, y + 3);
      const e2 = !S(x - 2, y) || !S(x + 2, y) || !S(x, y - 2) || !S(x, y + 2);
      if (e3 && !e2) px.set(x, y, BRASS[(x + y) % 2 ? 4 : 3]);
    }
}

export const shieldBrass = (px: Px, seed: number) => shield(px, seed, BRASS, false);
export const shieldIron = (px: Px, seed: number) => shield(px, seed, IRON, true);

/** 16×16 iron corner bracket with boss, rivets and rust; lighting stays top-left when flipped. */
export function fitting(seed: number, flipX: boolean, flipY: boolean): Px {
  const s = 16;
  const px = new Px(s, s);
  const n = noise2(seed);
  const r = rng(seed);
  const base = (x: number, y: number) => {
    const armX = y < 5 && x < s && !(x > s - 5 && y > 4 - (s - 1 - x));
    const armY = x < 5 && y < s && !(y > s - 5 && x > 4 - (s - 1 - y));
    return armX || armY || Math.hypot(x - 3, y - 3) < 4.2;
  };
  const shape = (x: number, y: number) => base(flipX ? s - 1 - x : x, flipY ? s - 1 - y : y);
  paint(px, shape, (x, y) => 0.48 + (fbm(n, x * 0.25, y * 0.25, 2) - 0.5) * 0.5, IRON, { outline: OUTLINE_IRON, bevel: 0.32 });
  const S = bounded(px, shape);
  for (let y = 0; y < s; y++) for (let x = 0; x < s; x++) if (S(x, y) && r() < 0.06 && px.alpha(x, y)) px.set(x, y, RUST[Math.floor(r() * 3)]);
  const m = (x: number, y: number): [number, number] => [flipX ? s - 2 - x : x, flipY ? s - 2 - y : y];
  for (const [x, y] of [[2, 2], [11, 1], [1, 11]] as const) {
    const [a, b] = m(x, y);
    rivet(px, a, b, IRON);
  }
  return px;
}

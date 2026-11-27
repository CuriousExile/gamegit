import { BRASS, CLOTH, GOLD_LIQUID, hex, LEATHER, OUTLINE, STONE, WAX } from './palettes';
import { bounded, paint, Px } from './px';
import { fbm, noise2, quant, rng } from './rng';

/** Irregular stone wall: bricks of varying size and tone, chipped corners, cracks. */
export function stone(px: Px, seed: number): void {
  const r = rng(seed);
  const n = noise2(seed);
  let y = -Math.floor(r() * 6);
  while (y < px.h) {
    const rh = 8 + Math.floor(r() * 7);
    let x = -Math.floor(r() * 24);
    while (x < px.w) {
      const bw = 12 + Math.floor(r() * 30);
      const v0 = 0.25 + r() * 0.42;
      const crack = new Set<string>();
      if (r() < 0.3) {
        let cx = x + Math.floor(r() * bw);
        let cy = y + Math.floor(r() * rh);
        for (let k = 0; k < 6 + r() * 8; k++) {
          crack.add(`${cx},${cy}`);
          cx += r() < 0.6 ? 1 : 0;
          cy += Math.floor(r() * 3) - 1;
        }
      }
      const chip = r() < 0.4;
      for (let yy = y; yy < y + rh; yy++)
        for (let xx = x; xx < x + bw; xx++) {
          if (xx < 0 || yy < 0 || xx >= px.w || yy >= px.h) continue;
          const ly = yy - y;
          const lx = xx - x;
          let v: number;
          if (ly === rh - 1 || lx === bw - 1 || (chip && lx + ly < 2)) v = -1;
          else {
            v = v0 + (fbm(n, xx * 0.11, yy * 0.11, 3) - 0.5) * 0.5 + (fbm(n, xx * 0.5, yy * 0.5, 1) - 0.5) * 0.1;
            if (ly === 0 || lx === 0) v += 0.16;
            if (ly === rh - 2 || lx === bw - 2) v -= 0.14;
            if (crack.has(`${xx},${yy}`)) v -= 0.45;
          }
          px.set(xx, yy, quant(v, STONE, xx, yy));
        }
      x += bw;
    }
    y += rh;
  }
}

/** Dark leather panel with stitched border. */
export function leather(px: Px, seed: number): void {
  const n = noise2(seed);
  const { w, h } = px;
  paint(px, () => true, (x, y) => 0.5 + (fbm(n, x * 0.04, y * 0.04, 4) - 0.5) * 0.7 + (fbm(n, x * 0.3, y * 0.3, 2) - 0.5) * 0.18, LEATHER, {
    outline: OUTLINE,
    bevel: 0.2,
  });
  const stitch = hex('#8a6a42');
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) if (Math.min(x, y, w - 1 - x, h - 1 - y) === 3 && (x + y) % 4 < 2) px.set(x, y, stitch);
}

/** Lumpy wax seal with embossed ring. */
export function wax(px: Px, seed: number): void {
  const n = noise2(seed);
  const { w, h } = px;
  const cx = w / 2;
  const cy = h / 2;
  const R = Math.min(w, h) / 2 - 0.5;
  paint(
    px,
    (x, y) => {
      const dx = x + 0.5 - cx;
      const dy = y + 0.5 - cy;
      const a = Math.atan2(dy, dx);
      return Math.hypot(dx, dy) < R * (0.82 + fbm(n, Math.cos(a) * 1.6 + 5, Math.sin(a) * 1.6 + 5, 3) * 0.3);
    },
    (x, y) => {
      const dx = x + 0.5 - cx;
      const dy = y + 0.5 - cy;
      const d = Math.hypot(dx, dy);
      let v = 0.6 - ((dx + dy) / (2 * R)) * 0.45 + (fbm(n, x * 0.2, y * 0.2, 2) - 0.5) * 0.2;
      if (Math.abs(d - R * 0.6) < 0.8) v -= 0.3;
      else if (Math.abs(d - R * 0.6 - 1.2) < 0.7) v += 0.2;
      return v;
    },
    WAX,
    { outline: hex('#1a0202'), bevel: 0.25 },
  );
}

export type ClothColor = keyof typeof CLOTH;

/** Cloth ribbon/banner with folds, weave and stitching; swallowtail end(s). */
export function cloth(px: Px, seed: number, color: ClothColor = 'red', both = false): void {
  const pal = CLOTH[color];
  const n = noise2(seed);
  const { w, h } = px;
  const nd = Math.min(7, h / 2);
  paint(
    px,
    (x, y) => {
      const t = Math.abs(y + 0.5 - h / 2) / (h / 2);
      if (x > w - 1 - nd * (1 - t)) return false;
      if (both && x < nd * (1 - t)) return false;
      return true;
    },
    (x, y) => {
      let v = 0.55 + 0.2 * Math.sin(x * 0.18 + fbm(n, x * 0.04, y * 0.08, 2) * 7) + ((x + y) & 1 ? 0.04 : -0.04) + (fbm(n, x * 0.1 + 9, y * 0.25, 3) - 0.5) * 0.3;
      if ((y === 2 || y === h - 3) && x % 3 === 0) v += 0.5;
      return v;
    },
    pal,
    { outline: hex('#120405'), bevel: 0.22 },
  );
}

/** Glass vial filled with bubbling gold to `frac`, brass caps at both ends. */
export function vial(px: Px, seed: number, frac = 0.5): void {
  const { w, h } = px;
  const r = rng(seed);
  const n = noise2(seed);
  const rr = h / 2;
  const S = bounded(px, (x, y) => {
    const dx = x < rr ? rr - 0.5 - x : x > w - rr - 0.5 ? x - (w - rr - 0.5) : 0;
    const dy = y + 0.5 - h / 2;
    return dx * dx + dy * dy <= rr * rr;
  });
  const lim = 4 + (w - 8) * Math.max(0, Math.min(1, frac));
  const glass = hex('#17120e');
  const glassHi = hex('#4a3e33');
  const shine = hex('#fff6d8');
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      if (!S(x, y)) continue;
      if (!S(x - 1, y) || !S(x + 1, y) || !S(x, y - 1) || !S(x, y + 1)) {
        px.set(x, y, OUTLINE);
        continue;
      }
      if (x < 4 || x > w - 5) {
        px.set(x, y, quant(0.55 + (y < h / 2 ? 0.25 : -0.25), BRASS, x, y));
        continue;
      }
      if (x < lim) {
        let v = 0.45 + (y < h * 0.4 ? 0.3 : 0) - (y > h * 0.7 ? 0.2 : 0) + Math.sin(x * 0.5 + fbm(n, x * 0.2, y * 0.3, 2) * 4) * 0.1;
        if (r() < 0.05) v += 0.5;
        if (x === Math.floor(lim) - 1) v += 0.3;
        px.set(x, y, quant(v, GOLD_LIQUID, x, y));
      } else px.set(x, y, y === 2 ? glassHi : glass);
      if (y === 2 && x % 2 === 0) px.set(x, y, shine, 110);
    }
}

import { quant, type Rgb } from './rng';

/** An RGBA bitmap in art pixels (one art pixel = ART_PX CSS pixels). */
export class Px {
  readonly data: Uint8ClampedArray;
  constructor(readonly w: number, readonly h: number) {
    this.data = new Uint8ClampedArray(w * h * 4);
  }
  set(x: number, y: number, c: Rgb, a = 255): void {
    if (x < 0 || y < 0 || x >= this.w || y >= this.h) return;
    const i = (y * this.w + x) * 4;
    this.data[i] = c[0];
    this.data[i + 1] = c[1];
    this.data[i + 2] = c[2];
    this.data[i + 3] = a;
  }
  alpha(x: number, y: number): number {
    if (x < 0 || y < 0 || x >= this.w || y >= this.h) return 0;
    return this.data[(y * this.w + x) * 4 + 3];
  }
  clear(x: number, y: number): void {
    if (x < 0 || y < 0 || x >= this.w || y >= this.h) return;
    this.data[(y * this.w + x) * 4 + 3] = 0;
  }
  /** Draw a 1-px outline around the opaque shape, outside of it. */
  outlineOut(c: Rgb): void {
    const marks: [number, number][] = [];
    for (let y = 0; y < this.h; y++)
      for (let x = 0; x < this.w; x++)
        if (!this.alpha(x, y) && (this.alpha(x - 1, y) || this.alpha(x + 1, y) || this.alpha(x, y - 1) || this.alpha(x, y + 1)))
          marks.push([x, y]);
    for (const [x, y] of marks) this.set(x, y, c);
  }
}

export type Shape = (x: number, y: number) => boolean;

export const bounded = (px: Px, shape: Shape): Shape => (x, y) => x >= 0 && y >= 0 && x < px.w && y < px.h && shape(x, y);

export interface PaintOpts {
  outline?: Rgb;
  bevel?: number;
}

/** Fill `shape` with dithered `val` values; inner outline and top-left-lit bevel. */
export function paint(px: Px, shape: Shape, val: (x: number, y: number) => number, pal: readonly Rgb[], o: PaintOpts = {}): Shape {
  const S = bounded(px, shape);
  const out = (x: number, y: number) => !S(x, y);
  for (let y = 0; y < px.h; y++)
    for (let x = 0; x < px.w; x++) {
      if (!S(x, y)) continue;
      if (o.outline && (out(x - 1, y) || out(x + 1, y) || out(x, y - 1) || out(x, y + 1))) {
        px.set(x, y, o.outline);
        continue;
      }
      let v = val(x, y);
      if (o.bevel) {
        const tl = out(x - 2, y) || out(x, y - 2) || out(x - 1, y - 1);
        const br = out(x + 2, y) || out(x, y + 2) || out(x + 1, y + 1);
        if (tl && !br) v += o.bevel;
        else if (br && !tl) v -= o.bevel;
      }
      px.set(x, y, quant(v, pal, x, y));
    }
  return S;
}

/** A 2×2 rivet head with highlight and shadow. */
export function rivet(px: Px, x: number, y: number, pal: readonly Rgb[]): void {
  const n = pal.length;
  px.set(x, y, pal[n - 1]);
  px.set(x + 1, y, pal[n - 3]);
  px.set(x, y + 1, pal[n - 3]);
  px.set(x + 1, y + 1, pal[1]);
  px.set(x + 2, y + 1, pal[0]);
  px.set(x + 1, y + 2, pal[0]);
}

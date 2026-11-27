import { describe, expect, it } from 'vitest';
import { fitting, generate, seedFrom, sprite, type TexKind } from './index';

const KINDS: TexKind[] = ['stone', 'wood', 'woodframe', 'parchment', 'brass', 'woodbtn', 'leather', 'wax', 'cloth', 'ironframe', 'iron', 'vial', 'rod', 'shieldb', 'shieldi'];

describe('forge', () => {
  it('same_seed_same_pixels', () => {
    for (const k of KINDS) {
      const a = generate(k, 60, 20, 42);
      const b = generate(k, 60, 20, 42);
      expect(Array.from(a.data), k).toEqual(Array.from(b.data));
    }
  });

  it('different_seed_differs', () => {
    for (const k of ['stone', 'wood', 'parchment', 'brass', 'cloth'] as TexKind[]) {
      const a = generate(k, 60, 20, 1);
      const b = generate(k, 60, 20, 2);
      expect(Array.from(a.data), k).not.toEqual(Array.from(b.data));
    }
  });

  it('torn_parchment_has_transparent_border_pixels', () => {
    const p = generate('parchment', 80, 40, 7, { torn: true });
    let transparent = 0;
    for (let x = 0; x < p.w; x++) if (p.alpha(x, 0) === 0) transparent++;
    expect(transparent).toBeGreaterThan(0);
    expect(p.alpha(40, 20)).toBe(255);
  });

  it('woodframe_inner_area_transparent', () => {
    const f = generate('woodframe', 60, 40, 3, { t: 8 });
    expect(f.alpha(30, 20)).toBe(0);
    expect(f.alpha(3, 3)).toBe(255);
  });

  it('sprites_have_dark_outline', () => {
    const s = sprite('sword');
    const isOutline = (x: number, y: number) => {
      const i = (y * s.w + x) * 4;
      return s.data[i + 3] === 255 && s.data[i] === 0x12 && s.data[i + 1] === 0x0a && s.data[i + 2] === 0x06;
    };
    let edges = 0;
    for (let y = 0; y < s.h; y++)
      for (let x = 0; x < s.w; x++) {
        if (!s.alpha(x, y) || isOutline(x, y)) continue;
        for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
          if (!s.alpha(x + dx, y + dy)) throw new Error(`fill pixel ${x},${y} touches transparency without outline`);
        }
        edges++;
      }
    expect(edges).toBeGreaterThan(10);
  });

  it('fitting_is_deterministic_and_flips', () => {
    const a = fitting(5, false, false);
    expect(Array.from(a.data)).toEqual(Array.from(fitting(5, false, false).data));
    expect(a.alpha(1, 1)).toBe(255);
    const f = fitting(5, true, true);
    expect(f.alpha(f.w - 2, f.h - 2)).toBe(255);
  });

  it('seedFrom_is_stable', () => {
    expect(seedFrom('quest:12')).toBe(seedFrom('quest:12'));
    expect(seedFrom('quest:12')).not.toBe(seedFrom('quest:13'));
    expect(Number.isInteger(seedFrom('x'))).toBe(true);
  });
});

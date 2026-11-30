import { BRASS, hex, IRON, SPRITE_OUTLINE } from './palettes';
import { Px, rivet } from './px';
import { fbm, noise2, quant } from './rng';

export type SpriteName = 'sword' | 'eye' | 'skull' | 'pin' | 'scroll' | 'door' | 'coin' | 'avatar';

interface GridSprite {
  p: Record<string, string>;
  g: string[];
}

const GRIDS: Record<Exclude<SpriteName, 'coin' | 'avatar'>, GridSprite> = {
  sword: {
    p: { w: '#eef3f6', l: '#a4b0ba', g: '#e8b030', h: '#c88a18', b: '#6a3a18', p: '#f8d870' },
    g: ['...........ww', '..........wwl', '.........wwl.', '........wwl..', '.......wwl...', '......wwl....', '..g..wwl.....', '..hgwwl......', '...hgl.......', '...bhg.......', '..bb.hg......', '.pb..........', 'pp...........'],
  },
  eye: {
    p: { w: '#f2ead8', i: '#3a7a9a', k: '#141014', l: '#ffffff', s: '#c8b89a' },
    g: ['....sssss....', '..sswwwwwss..', '.swwwiiiwwws.', 'swwwiikliwwws', '.swwwiiiwwws.', '..sswwwwwss..', '....sssss....'],
  },
  skull: {
    p: { w: '#f0e8d4', s: '#b8ac94', k: '#1a1210' },
    g: ['..wwwww..', '.wwwwwww.', 'wwwwwwwww', 'wkkwwwkkw', 'wkkwswkkw', 'swwwkwwws', '.wwwwwww.', '..w.w.w..', '..wswsw..'],
  },
  pin: { p: { r: '#c0201a', R: '#ff8a78', d: '#6a0808', n: '#b8bcc4' }, g: ['.rrr.', 'rRrrr', 'rrrrd', '.rdd.', '..n..', '..n..'] },
  scroll: {
    p: { b: '#7a4a1e', B: '#b07a3a', p: '#f0dca8', d: '#c8a86a', k: '#5a3a1a' },
    g: ['.BBBBBBBBBB.', 'bbbbbbbbbbbb', '.pppppppppp.', '.pkkkkkkkpp.', '.pppppppppp.', '.pkkkkkpppp.', '.pppppppppp.', '.dddddddddd.', 'bbbbbbbbbbbb', '.BBBBBBBBBB.'],
  },
  door: {
    p: { a: '#8a5a2c', b: '#4a2c12', g: '#f0c040', i: '#5a5e68' },
    g: ['..bbbbbb..', '.baaaaaab.', 'baababaaab', 'iiiiiiiiii', 'baababaaab', 'baababagab', 'baababaaab', 'iiiiiiiiii', 'baababaaab', 'bbbbbbbbbb'],
  },
};

function coin(): Px {
  const px = new Px(11, 11);
  for (let y = 0; y < 11; y++)
    for (let x = 0; x < 11; x++) {
      const d = Math.hypot(x - 5, y - 5);
      if (d > 4.5) continue;
      let v = 0.62 - ((x + y - 10) / 20) * 0.6;
      if (Math.abs(d - 3) < 0.6) v -= 0.3;
      if (x === 4 && y === 4) v = 1;
      if (d > 3.9) v -= 0.15;
      px.set(x, y, quant(v, BRASS, x, y, 0.4));
    }
  return px;
}

function avatar(): Px {
  const px = new Px(18, 18);
  const n = noise2(5);
  const face = ['...hhhhhh...', '..hhhhhhhh..', '.hhhhhhhhhh.', '.hhssssssshh', '.hsskssskssh', '.hssssssssh.', '..sssmmsss..', '...ssssss...', '..cccssccc..', '.cccccccccc.', 'cccgccccgccc', 'cccccccccccc'];
  const fp: Record<string, string> = { h: '#5a3418', s: '#e0b088', k: '#1a1010', m: '#8a3a2a', c: '#5a3a8a', g: '#f0c040' };
  const bg = ['#0c1420', '#142030', '#1c2c40', '#243850'].map(hex);
  for (let y = 0; y < 18; y++)
    for (let x = 0; x < 18; x++) {
      const d = Math.hypot(x + 0.5 - 9, y + 0.5 - 9);
      if (d > 9) continue;
      if (d > 6.6) {
        const v = 0.5 - ((x + y - 18) / 36) * 0.8 + (fbm(n, x * 0.4, y * 0.4, 2) - 0.5) * 0.3;
        px.set(x, y, d > 8.4 || Math.abs(d - 6.8) < 0.3 ? hex('#050507') : quant(v, IRON, x, y));
        continue;
      }
      px.set(x, y, quant(0.4 + (fbm(n, x * 0.3, y * 0.3, 2) - 0.5) * 0.4, bg, x, y));
      const fy = y - 4;
      const fx = x - 3;
      if (fy >= 0 && fy < 12 && fx >= 0 && fx < 12) {
        const ch = face[fy][fx];
        if (ch !== '.') px.set(x, y, hex(fp[ch]));
      }
    }
  for (const [x, y] of [[8, 0], [8, 16], [0, 8], [16, 8]] as const) rivet(px, x, y, IRON);
  return px;
}

/** Pixel sprite with a 1-px dark outline (except the avatar, which has its own frame). */
export function sprite(name: SpriteName, flip = false): Px {
  if (name === 'avatar') return avatar();
  let src: Px;
  if (name === 'coin') src = coin();
  else {
    const { p, g } = GRIDS[name];
    const w = Math.max(...g.map((r) => r.length));
    src = new Px(w, g.length);
    g.forEach((row, y) => [...row].forEach((ch, x) => ch !== '.' && p[ch] && src.set(flip ? w - 1 - x : x, y, hex(p[ch]))));
  }
  const out = new Px(src.w + 2, src.h + 2);
  for (let y = 0; y < src.h; y++)
    for (let x = 0; x < src.w; x++) {
      const i = (y * src.w + x) * 4;
      if (src.data[i + 3]) out.set(x + 1, y + 1, [src.data[i], src.data[i + 1], src.data[i + 2]]);
    }
  out.outlineOut(SPRITE_OUTLINE);
  return out;
}

/** Shop icon palette (R16): `.` is transparent, `0`-`9`, `a`, `b` index these colours. */
export const PALETTE_12: [string, string][] = [
  ['0', '#0a0502'],
  ['1', '#f4efe2'],
  ['2', '#8c8f96'],
  ['3', '#6b3f1c'],
  ['4', '#c9a06a'],
  ['5', '#c0301e'],
  ['6', '#e8892a'],
  ['7', '#f3c75a'],
  ['8', '#3f9a3c'],
  ['9', '#2f6bbf'],
  ['a', '#7b3fb0'],
  ['b', '#e07aa8'],
];
export const PALETTE_NAMES: Record<string, string> = {
  '0': 'black', '1': 'white', '2': 'grey', '3': 'brown', '4': 'tan', '5': 'red',
  '6': 'orange', '7': 'yellow', '8': 'green', '9': 'blue', a: 'purple', b: 'pink',
};

/** A 12 × 12 shop icon grid as a bitmap with the usual dark outline. */
export function iconPx(rows: string[]): Px {
  const pal = Object.fromEntries(PALETTE_12);
  const src = new Px(12, 12);
  rows.slice(0, 12).forEach((row, y) => [...row.slice(0, 12)].forEach((ch, x) => pal[ch] && src.set(x, y, hex(pal[ch]))));
  const out = new Px(14, 14);
  for (let y = 0; y < 12; y++)
    for (let x = 0; x < 12; x++) {
      const i = (y * 12 + x) * 4;
      if (src.data[i + 3]) out.set(x + 1, y + 1, [src.data[i], src.data[i + 1], src.data[i + 2]]);
    }
  out.outlineOut(SPRITE_OUTLINE);
  return out;
}

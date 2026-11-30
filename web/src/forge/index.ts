/**
 * Forge — procedural pixel-art textures for the Guild Hall theme.
 * Every surface is generated from a seed, so nothing visibly repeats and nothing is downloaded.
 */
import { brass, iron, ironframe, shieldBrass, shieldIron } from './metal';
import { cloth, leather, stone, vial, wax, type ClothColor } from './misc';
import { parchment } from './parchment';
import { Px } from './px';
import { rod, wood, woodbtn, woodframe } from './wood';

export { fitting } from './metal';
export { Px } from './px';
export { seedFrom } from './rng';
export { iconPx, PALETTE_12, PALETTE_NAMES, sprite, type SpriteName } from './sprites';

/** CSS pixels per art pixel. */
export const ART_PX = 3;

export type TexKind = 'stone' | 'wood' | 'woodframe' | 'parchment' | 'brass' | 'woodbtn' | 'leather' | 'wax' | 'cloth' | 'ironframe' | 'iron' | 'vial' | 'rod' | 'shieldb' | 'shieldi';

export interface TexOpts {
  dir?: 'h' | 'v';
  plank?: number;
  dark?: boolean;
  lift?: number;
  nails?: boolean;
  /** frame thickness in art pixels */
  t?: number;
  torn?: boolean;
  color?: ClothColor;
  /** swallowtail on both ends */
  both?: boolean;
  /** fill fraction for vials */
  frac?: number;
}

/** Generate a texture of `w`×`h` art pixels. Deterministic for equal arguments. */
export function generate(kind: TexKind, w: number, h: number, seed: number, o: TexOpts = {}): Px {
  const px = new Px(Math.max(4, Math.round(w)), Math.max(4, Math.round(h)));
  switch (kind) {
    case 'stone': stone(px, seed); break;
    case 'wood': wood(px, seed, o); break;
    case 'woodframe': woodframe(px, seed, o.t ?? 8); break;
    case 'parchment': parchment(px, seed, o.torn ?? false); break;
    case 'brass': brass(px, seed); break;
    case 'woodbtn': woodbtn(px, seed, o.lift ?? 0.14); break;
    case 'leather': leather(px, seed); break;
    case 'wax': wax(px, seed); break;
    case 'cloth': cloth(px, seed, o.color ?? 'red', o.both ?? false); break;
    case 'ironframe': ironframe(px, seed, o.t ?? 4); break;
    case 'iron': iron(px, seed); break;
    case 'vial': vial(px, seed, o.frac ?? 0.5); break;
    case 'rod': rod(px, seed); break;
    case 'shieldb': shieldBrass(px, seed); break;
    case 'shieldi': shieldIron(px, seed); break;
  }
  return px;
}

/** Render to a PNG data URL (browser only). */
export function toDataUrl(px: Px): string | null {
  const c = document.createElement('canvas');
  c.width = px.w;
  c.height = px.h;
  const ctx = c.getContext('2d');
  if (!ctx || typeof ImageData === 'undefined') return null;
  ctx.putImageData(new ImageData(new Uint8ClampedArray(px.data), px.w, px.h), 0, 0);
  return c.toDataURL();
}

/** Draw into an existing canvas element (for sprites). */
export function drawInto(canvas: HTMLCanvasElement, px: Px): boolean {
  canvas.width = px.w;
  canvas.height = px.h;
  const ctx = canvas.getContext('2d');
  if (!ctx || typeof ImageData === 'undefined') return false;
  ctx.putImageData(new ImageData(new Uint8ClampedArray(px.data), px.w, px.h), 0, 0);
  return true;
}


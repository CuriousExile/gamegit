import type { Rgb } from './rng';

export const hex = (h: string): Rgb => [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16)];
const pal = (a: string[]): Rgb[] => a.map(hex);

export const WOODS = [
  pal(['#24140a', '#3a2212', '#50301a', '#684022', '#80522c', '#99673a']),
  pal(['#1e120b', '#2e1c10', '#402816', '#54351e', '#684428', '#7d5432']),
  pal(['#26120b', '#3c1d12', '#52291a', '#6a3622', '#82452c', '#985638']),
];
export const WOODS_DARK = [
  pal(['#120a05', '#1c1009', '#28170d', '#352012', '#432a18', '#52341e']),
  pal(['#140b07', '#20120b', '#2c1a10', '#3a2316', '#482c1b', '#563621']),
];
export const PARCH = pal(['#4a2c12', '#7a5428', '#9c7640', '#b99558', '#cfae70', '#dfc387', '#ead59e', '#f3e3b6']);
export const BRASS = pal(['#3a2204', '#5e3c0a', '#875a12', '#b0801c', '#d4a332', '#ecc458', '#f8de8a', '#fff3c4']);
export const IRON = pal(['#0c0c0f', '#1b1c21', '#2c2e35', '#40434c', '#575b66', '#737885', '#9aa0ac']);
export const STONE = pal(['#0b0908', '#131010', '#1a1615', '#211c1a', '#29231f', '#312a25', '#3a3229']);
export const WAX = pal(['#2a0404', '#4a0808', '#6e1010', '#951a16', '#b8302a', '#d85a4a', '#f08a78']);
export const LEATHER = pal(['#120b07', '#1a110b', '#22170f', '#2b1d13', '#352418', '#402c1d']);
export const GOLD_LIQUID = pal(['#6a3c00', '#9a5e04', '#c8860e', '#e8aa22', '#f8cc4c', '#ffe98e']);
export const CLOTH = {
  red: pal(['#2a0606', '#4a0c0c', '#6c1414', '#8c1e1a', '#aa2c24', '#c84434']),
  green: pal(['#06200c', '#0c3414', '#14481e', '#1e5e2a', '#2a7436', '#3c8c46']),
  blue: pal(['#060c24', '#0c1838', '#14244e', '#1e3266', '#2a427e', '#3c5698']),
} as const;
export const RUST = pal(['#3a1c0c', '#5a2e14', '#7a4220']);
export const OUTLINE = hex('#140a04');
export const OUTLINE_IRON = hex('#050507');
export const SPRITE_OUTLINE = hex('#120a06');

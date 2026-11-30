import { Sprite } from './Sprite';

/** `12345` → `12 345` (space-grouped, sign kept). */
export function fmtNum(n: number): string {
  const s = String(Math.abs(Math.trunc(n))).replace(/\B(?=(\d{3})+(?!\d))/g, ' ');
  return n < 0 ? `−${s}` : s;
}

export const fmtGold = (n: number) => `${fmtNum(n)} gold`;

/** XP milli-points as whole points with at most one decimal: 12000 → "12", 1200 → "1.2". */
export const fmtXp = (milli: number) => String(Number((milli / 1000).toFixed(1)));

/** A gold amount: coin icon plus the amount in words, so colour or icon is never the only signal. */
export function Gold({ amount, className }: { amount: number; className?: string }) {
  return (
    <span className={`gold ${amount < 0 ? 'gold-negative' : ''} ${className ?? ''}`}>
      <Sprite name="coin" scale={2} /> <span>{fmtGold(amount)}</span>
    </span>
  );
}

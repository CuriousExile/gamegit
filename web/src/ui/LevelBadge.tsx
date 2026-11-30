import type { Level } from '../api';

export const levelText = (l: Pick<Level, 'level' | 'rank'>) => `Lv ${l.level} · ${l.rank}`;

export function LevelBadge({ level }: { level: Level }) {
  return <span className="level-badge">{levelText(level)}</span>;
}

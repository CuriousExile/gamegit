import { useQuery } from '@tanstack/react-query';
import { Link, useParams, useSearchParams } from 'react-router';
import { api } from '../api';
import { fmtXp } from '../ui/Gold';
import { levelText } from '../ui/LevelBadge';
import { RepoHeader, repoHref } from './RepoHeader';

export function LeaderboardPage() {
  const { slug = '', name = '' } = useParams();
  const [sp] = useSearchParams();
  const window = sp.get('window') === '30d' ? '30d' : 'all';
  const board = useQuery({ queryKey: ['leaderboard', slug, name, window], queryFn: () => api.leaderboard(slug, name, window) });
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="leaderboard" />
      <nav className="repo-tabs" aria-label="Window">
        {(
          [
            ['all', 'All time'],
            ['30d', 'Last 30 days'],
          ] as const
        ).map(([w, label]) => (
          <Link key={w} to={repoHref(slug, name, 'leaderboard', { window: w === 'all' ? undefined : w })} className={`repo-tab ${window === w ? 'active' : ''}`} aria-current={window === w ? 'page' : undefined}>
            {label}
          </Link>
        ))}
      </nav>
      <section className="panel">
        {board.error && <p role="alert">{(board.error as Error).message}</p>}
        <table className="ledger-table" aria-label="Leaderboard">
          <thead>
            <tr>
              <th className="num">Rank</th>
              <th>Player</th>
              <th>Level</th>
              <th className="num">XP</th>
            </tr>
          </thead>
          <tbody>
            {board.data?.map((r) => (
              <tr key={r.rank}>
                <td className="num">{r.rank}</td>
                <td>{r.user ? <Link to={`/u/${encodeURIComponent(r.user.username)}`}>{r.user.display_name}</Link> : 'someone'}</td>
                <td>{levelText(r.level)}</td>
                <td className="num">{fmtXp(r.xp_milli)}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {board.data?.length === 0 && <div className="diff-placeholder">No XP earned here {window === '30d' ? 'in the last 30 days' : 'yet'}.</div>}
      </section>
    </div>
  );
}

import { useQuery } from '@tanstack/react-query';
import { Link, useParams } from 'react-router';
import { api } from '../api';
import { fmtXp } from '../ui/Gold';
import { LevelBadge } from '../ui/LevelBadge';
import { when } from './Commits';

const KIND: Record<string, string> = { author: 'merged', review: 'reviewed', reversal: 'reverted' };

export function ProfilePage() {
  const { username = '' } = useParams();
  const q = useQuery({ queryKey: ['profile', username], queryFn: () => api.profile(username) });
  if (q.error) return <p className="on-stone" role="alert">{(q.error as Error).message}</p>;
  const p = q.data;
  if (!p) return null;
  const points = Math.floor(p.xp_milli / 1000);
  const { level, floor, next } = p.level;
  const pct = next === null ? 100 : Math.round(((points - floor) / (next - floor)) * 100);
  return (
    <div className="repo-page game-page">
      <div className="mr-head">
        <h1 className="mr-title">{p.user.display_name}</h1>
        <LevelBadge level={p.level} />
      </div>
      <section className="panel" aria-label="Experience">
        <h3>Experience</h3>
        <div
          className="vial"
          role="progressbar"
          aria-label={next === null ? 'Maximum level' : `Progress to level ${level + 1}`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={pct}
        >
          <div className="vial-fill" style={{ width: `${pct}%` }} />
        </div>
        <p>{next === null ? `${points} XP (maximum level)` : `${points} / ${next} XP`}</p>
      </section>
      <div className="purse-cards">
        <section className="panel" aria-label="Guild">
          <h3>Guild</h3>
          <p>Manager: {p.manager ? <Link to={`/u/${encodeURIComponent(p.manager.username)}`}>{p.manager.display_name}</Link> : 'none'}</p>
          {p.reports.length > 0 && (
            <p>
              Reports:{' '}
              {p.reports.map((r, i) => (
                <span key={r.id}>
                  {i > 0 && ', '}
                  <Link to={`/u/${encodeURIComponent(r.username)}`}>{r.display_name}</Link>
                </span>
              ))}
            </p>
          )}
        </section>
        <section className="panel" aria-label="Recent XP">
          <h3>Recent XP</h3>
          <ul className="plain-list">
            {p.recent.map((x, i) => (
              <li key={i}>
                <span className={x.xp_milli < 0 ? 'stat-del' : 'stat-add'}>{`${x.xp_milli > 0 ? '+' : ''}${fmtXp(x.xp_milli)} XP`}</span> {KIND[x.kind] ?? x.kind}{' '}
                {x.project && x.repo && x.mr_number != null && (
                  <Link to={`/p/${encodeURIComponent(x.project)}/r/${encodeURIComponent(x.repo)}/mrs/${x.mr_number}`}>
                    {x.repo}!{x.mr_number} {x.mr_title}
                  </Link>
                )}{' '}
                <span className="commit-meta">{when(x.earned_at)}</span>
              </li>
            ))}
          </ul>
          {p.recent.length === 0 && <p className="commit-meta">No XP yet.</p>}
        </section>
      </div>
    </div>
  );
}

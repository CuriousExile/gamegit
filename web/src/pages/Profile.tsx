import { useQuery } from '@tanstack/react-query';
import { Link, useParams } from 'react-router';
import { api, type XpLine } from '../api';
import { mrHref, repoHref } from '../paths';
import { Avatar, UserLink } from '../ui/Avatar';
import { ContributionCalendar, localDay } from '../ui/ContributionCalendar';
import { fmtXp } from '../ui/Gold';
import { LevelBadge } from '../ui/LevelBadge';
import { RepoCard } from './Owner';
import { when } from './Commits';

const KIND: Record<string, string> = { author: 'merged', review: 'reviewed', reversal: 'reverted' };

export function RecentXp({ lines }: { lines: XpLine[] }) {
  if (lines.length === 0) return <p className="commit-meta">No XP yet.</p>;
  return (
    <ul className="plain-list">
      {lines.map((x, i) => (
        <li key={i}>
          <span className={x.xp_milli < 0 ? 'stat-del' : 'stat-add'}>{`${x.xp_milli > 0 ? '+' : ''}${fmtXp(x.xp_milli)} XP`}</span> {KIND[x.kind] ?? x.kind}{' '}
          {x.project && x.repo && x.mr_number != null && (
            <Link to={mrHref(x.project, x.repo, x.mr_number)}>
              {x.repo}!{x.mr_number} {x.mr_title}
            </Link>
          )}{' '}
          <span className="commit-meta">{when(x.earned_at)}</span>
        </li>
      ))}
    </ul>
  );
}

/** A person's page: picture, bio, level, a year of commits, their repositories and XP. */
export function ProfilePage() {
  const { username = '' } = useParams();
  const q = useQuery({ queryKey: ['profile', username], queryFn: () => api.profile(username) });
  const me = useQuery({ queryKey: ['me'], queryFn: api.me, retry: false });
  const contrib = useQuery({ queryKey: ['contributions', username], queryFn: () => api.contributions(username, localDay(new Date())), retry: false });
  if (q.error) return <p className="on-stone" role="alert">{(q.error as Error).message}</p>;
  const p = q.data;
  if (!p) return null;
  const points = Math.floor(p.xp_milli / 1000);
  const { level, floor, next } = p.level;
  const pct = next === null ? 100 : Math.round(((points - floor) / (next - floor)) * 100);
  const mine = me.data?.username.toLowerCase() === p.user.username.toLowerCase();
  return (
    <div className="profile">
      <aside className="profile-side" aria-label="About">
        <Avatar username={p.user.username} size={200} />
        <h1 className="profile-name">{p.user.display_name}</h1>
        <div className="muted profile-handle">@{p.user.username}</div>
        <LevelBadge level={p.level} />
        {p.bio && <p className="profile-bio">{p.bio}</p>}
        {mine && (
          <Link to="/settings" className="text-btn profile-edit">
            Edit profile
          </Link>
        )}
        <section aria-label="Guild" className="profile-guild">
          <h3>Guild</h3>
          <p>Manager: {p.manager ? <UserLink user={p.manager} /> : 'none'}</p>
          {p.reports.length > 0 && (
            <div>
              Reports:
              <ul className="plain-list">
                {p.reports.map((r) => (
                  <li key={r.id}>
                    <UserLink user={r} />
                  </li>
                ))}
              </ul>
            </div>
          )}
        </section>
      </aside>
      <div className="profile-main">
        <section className="panel" aria-label="Commit activity">
          {contrib.data ? <ContributionCalendar data={contrib.data} /> : <p className="muted">Loading activity…</p>}
        </section>
        <section aria-label="Repositories">
          <h2 className="section-head">Repositories</h2>
          {p.repos.length === 0 ? (
            <p className="muted">{mine ? 'You have no repositories yet.' : 'No repositories you can see.'}</p>
          ) : (
            <ul className="repo-cards">
              {p.repos.map((r) => (
                <RepoCard key={r.name} r={r} />
              ))}
            </ul>
          )}
        </section>
        <div className="dash-cols">
          <section className="panel" aria-label="Contributed to">
            <h3>Contributed to</h3>
            <ul className="plain-list">
              {contrib.data?.repos.map((r) => (
                <li key={`${r.owner}/${r.name}`}>
                  <Link to={repoHref(r.owner, r.name)}>
                    {r.owner}/{r.name}
                  </Link>{' '}
                  <span className="muted">
                    {r.commits} commit{r.commits === 1 ? '' : 's'}
                  </span>
                </li>
              ))}
            </ul>
            {contrib.data?.repos.length === 0 && <p className="muted">Nothing you can see.</p>}
          </section>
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
            <h3>Recent XP</h3>
            <RecentXp lines={p.recent} />
          </section>
        </div>
      </div>
    </div>
  );
}

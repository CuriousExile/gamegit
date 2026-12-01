import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { Link } from 'react-router';
import { api } from '../api';
import { ownerHref, repoHref, userHref } from '../paths';
import { Avatar } from '../ui/Avatar';
import { ContributionCalendar, localDay } from '../ui/ContributionCalendar';
import { fmtXp } from '../ui/Gold';
import { LevelBadge } from '../ui/LevelBadge';
import { RecentXp } from './Profile';

/** The first page after signing in: my repositories, my year of commits, my teams and XP. */
export function DashboardPage() {
  const me = useQuery({ queryKey: ['me'], queryFn: api.me });
  const username = me.data?.username ?? '';
  const repos = useQuery({ queryKey: ['repos', 'member'], queryFn: () => api.allRepos('member') });
  const teams = useQuery({ queryKey: ['projects'], queryFn: api.projects });
  const contrib = useQuery({ queryKey: ['contributions', username], queryFn: () => api.contributions(username, localDay(new Date())), enabled: !!username });
  const profile = useQuery({ queryKey: ['profile', username], queryFn: () => api.profile(username), enabled: !!username });
  const [filter, setFilter] = useState('');
  const shown = (repos.data ?? []).filter((r) => `${r.owner}/${r.name}`.includes(filter.toLowerCase()));
  return (
    <div className="dashboard">
      <aside className="dash-side" aria-label="Your repositories and teams">
        <div className="dash-side-head">
          <h2>Repositories</h2>
          <Link to="/new" className="text-btn primary small">
            New
          </Link>
        </div>
        <input className="dash-filter" type="search" placeholder="Find a repository…" aria-label="Find a repository" value={filter} onChange={(e) => setFilter(e.target.value)} />
        <ul className="dash-repos">
          {shown.map((r) => (
            <li key={`${r.owner}/${r.name}`}>
              <Avatar username={r.owner_kind === 'user' ? r.owner : `team:${r.owner}`} size={16} />
              <Link to={repoHref(r.owner, r.name)}>
                {r.owner}/<strong>{r.name}</strong>
              </Link>
              {r.visibility === 'private' && <span className="vis-tag">private</span>}
            </li>
          ))}
        </ul>
        {repos.data?.length === 0 && <p className="muted">No repositories yet. Create one under your name.</p>}
        <h2>Teams</h2>
        <ul className="dash-repos">
          {teams.data?.map((t) => (
            <li key={t.slug}>
              <Link to={ownerHref(t.slug)}>{t.name}</Link> <span className="muted">{t.role}</span>
            </li>
          ))}
        </ul>
        {teams.data?.length === 0 && (
          <p className="muted">
            No teams. <Link to="/teams">Found one</Link>
          </p>
        )}
      </aside>
      <div className="dash-main">
        <header className="dash-hello">
          {me.data && <Avatar username={me.data.username} size={56} />}
          <div>
            <h1 className="page-title">Welcome back{me.data ? `, ${me.data.display_name}` : ''}</h1>
            {profile.data && (
              <div className="dash-level">
                <LevelBadge level={profile.data.level} /> <span className="muted">{fmtXp(profile.data.xp_milli)} XP</span> ·{' '}
                <Link to={userHref(username)}>Your profile</Link>
              </div>
            )}
          </div>
        </header>
        <section className="panel" aria-label="Commit activity">
          {contrib.data ? <ContributionCalendar data={contrib.data} /> : <p className="muted">Loading activity…</p>}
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
            {contrib.data?.repos.length === 0 && <p className="muted">Commits you push show up here.</p>}
          </section>
          <section className="panel" aria-label="Recent XP">
            <h3>Recent XP</h3>
            {profile.data && <RecentXp lines={profile.data.recent.slice(0, 8)} />}
          </section>
        </div>
      </div>
    </div>
  );
}

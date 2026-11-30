import { useQuery } from '@tanstack/react-query';
import { Link, useParams } from 'react-router';
import { api, canManage, type Repo } from '../api';
import { questHref, repoHref, teamSettingsHref, userHref } from '../paths';
import { Avatar } from '../ui/Avatar';

export function RepoCard({ r, showOwner }: { r: Repo; showOwner?: boolean }) {
  return (
    <li className="repo-card">
      <div className="repo-card-head">
        <Link to={repoHref(r.owner, r.name)} className="repo-card-name">
          {showOwner && <span className="muted">{r.owner}/</span>}
          {r.name}
        </Link>
        <span className={`vis-tag ${r.visibility}`}>{r.visibility}</span>
      </div>
      {r.description && <p className="repo-card-desc">{r.description}</p>}
      <div className="repo-card-meta mono">{r.default_branch}</div>
    </li>
  );
}

/** A person's namespace or a team: its repositories (only those I may read). */
export function OwnerPage() {
  const { slug = '' } = useParams();
  const o = useQuery({ queryKey: ['owner', slug], queryFn: () => api.owner(slug), retry: false });
  if (o.error) return <p className="on-stone" role="alert">No user or team called “{slug}”.</p>;
  const d = o.data;
  if (!d) return null;
  const manage = d.role !== null && canManage(d.role);
  return (
    <div className="page">
      <header className="owner-head">
        {d.user ? <Avatar username={d.user.username} size={64} /> : <span className="team-badge" aria-hidden>{d.name.slice(0, 1).toUpperCase()}</span>}
        <div>
          <h1 className="page-title">{d.name}</h1>
          <div className="muted">
            {d.kind === 'user' ? (
              <>
                @{d.slug} · <Link to={userHref(d.user!.username)}>View profile</Link>
              </>
            ) : (
              <>Team · {d.slug}</>
            )}
          </div>
          {d.description && <p>{d.description}</p>}
        </div>
        <div className="owner-actions">
          {d.role && d.role !== 'guest' && <Link to={questHref(slug)} className="text-btn">Quests</Link>}
          {manage && (
            <Link to={teamSettingsHref(slug)} className="text-btn">
              {d.kind === 'team' ? 'Team settings' : 'Settings'}
            </Link>
          )}
          {manage && (
            <Link to={`/new?owner=${encodeURIComponent(slug)}`} className="text-btn primary">
              New repository
            </Link>
          )}
        </div>
      </header>
      <h2 className="section-head">Repositories</h2>
      {d.repos.length === 0 ? (
        <p className="muted">{manage ? 'No repositories yet — create the first one.' : 'No repositories you can see.'}</p>
      ) : (
        <ul className="repo-cards">
          {d.repos.map((r) => (
            <RepoCard key={r.name} r={r} />
          ))}
        </ul>
      )}
    </div>
  );
}

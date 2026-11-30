import { useQuery } from '@tanstack/react-query';
import { Link, useParams, useSearchParams } from 'react-router';
import { api, canDevelop } from '../api';
import { CodeSurface } from '../ui/CodeView';
import { when } from './Commits';
import { RepoHeader, repoHref } from './RepoHeader';
import { UserLink } from '../ui/Avatar';

const STATES: [string, string][] = [
  ['open', 'Open'],
  ['merged', 'Merged'],
  ['closed', 'Closed'],
  ['all', 'All'],
];

export function MergeRequestsPage() {
  const { slug = '', name = '' } = useParams();
  const [sp] = useSearchParams();
  const state = STATES.some(([s]) => s === sp.get('state')) ? sp.get('state')! : 'open';
  const project = useQuery({ queryKey: ['project', slug], queryFn: () => api.project(slug) });
  const list = useQuery({ queryKey: ['mrs', slug, name, state], queryFn: () => api.mrs(slug, name, state) });
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="mrs" />
      <div className="row">
        <nav className="repo-tabs" aria-label="Filter">
          {STATES.map(([s, label]) => (
            <Link key={s} to={repoHref(slug, name, 'mrs', { state: s === 'open' ? undefined : s })} className={`repo-tab ${state === s ? 'active' : ''}`} aria-current={state === s ? 'page' : undefined}>
              {label}
            </Link>
          ))}
        </nav>
        <span className="grow" />
        {project.data && canDevelop(project.data.role) && (
          <Link className="text-btn primary" to={repoHref(slug, name, 'mrs/new')}>
            New merge request
          </Link>
        )}
      </div>
      <CodeSurface seedKey={`mrs:${slug}/${name}`}>
        {list.error && <p role="alert">{(list.error as Error).message}</p>}
        <ul className="commit-list">
          {list.data?.map((m) => (
            <li key={m.number}>
              <span>
                <Link className="commit-title" to={repoHref(slug, name, `mrs/${m.number}`)}>
                  {m.title}
                </Link>
                <div className="commit-meta">
                  !{m.number} · <code>{m.source_branch}</code> → <code>{m.target_branch}</code> · <UserLink user={m.author} size={16} /> · {when(m.created_at)}
                </div>
              </span>
              <span className="commit-meta">{m.state === 'merged' && m.merge_method === 'push' ? 'merged outside' : m.state}</span>
              <span />
            </li>
          ))}
        </ul>
        {list.data?.length === 0 && <div className="diff-placeholder">No {state === 'all' ? '' : state} merge requests.</div>}
      </CodeSurface>
    </div>
  );
}

import { useQuery } from '@tanstack/react-query';
import { Link, useParams, useSearchParams } from 'react-router';
import { api, type CommitDto } from '../api';
import { CodeSurface } from '../ui/CodeView';
import { RepoHeader, repoHref, useRevSwitch } from './RepoHeader';

export function when(iso: string) {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleString();
}

export function CommitList({ slug, name, commits }: { slug: string; name: string; commits: CommitDto[] }) {
  return (
    <ul className="commit-list">
      {commits.map((c) => (
        <li key={c.oid}>
          <span>
            <Link className="commit-title" to={repoHref(slug, name, `commit/${c.oid}`)}>
              {c.title || '(no message)'}
            </Link>
            <div className="commit-meta">
              {c.author_name} · {when(c.authored_at)}
            </div>
          </span>
          <span className="commit-meta">{c.parents.length > 1 ? 'merge' : ''}</span>
          <Link className="oid" to={repoHref(slug, name, `commit/${c.oid}`)}>
            {c.short}
          </Link>
        </li>
      ))}
    </ul>
  );
}

export function CommitsPage() {
  const { slug = '', name = '' } = useParams();
  const [sp] = useSearchParams();
  const rev = sp.get('rev') || undefined;
  const path = sp.get('path') || undefined;
  const page = Number(sp.get('page') ?? 0) || 0;
  const q = useQuery({ queryKey: ['commits', slug, name, rev, path, page], queryFn: () => api.commits(slug, name, rev, path, page) });
  const switchRev = useRevSwitch(slug, name, 'commits', { path });
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="commits" rev={rev} onRev={switchRev} />
      <CodeSurface seedKey={`commits:${slug}/${name}`}>
        <div className="code-head">
          <span>History{path ? ` of ${path}` : ''}</span>
          <span className="diff-tools">
            {page > 0 && <Link to={repoHref(slug, name, 'commits', { rev, path, page: page - 1 || undefined })}>Newer</Link>}
            {q.data?.next_page !== undefined && <Link to={repoHref(slug, name, 'commits', { rev, path, page: q.data.next_page })}>Older</Link>}
          </span>
        </div>
        {q.error && <p role="alert">{(q.error as Error).message}</p>}
        {q.data && <CommitList slug={slug} name={name} commits={q.data.commits} />}
        {q.data?.commits.length === 0 && <div className="diff-placeholder">No commits.</div>}
      </CodeSurface>
    </div>
  );
}

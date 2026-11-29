import { useQuery } from '@tanstack/react-query';
import { Link, useParams } from 'react-router';
import { api, type FileDiff } from '../api';
import { useDiffMode } from '../settings';
import { CodeSurface } from '../ui/CodeView';
import { DiffView } from '../ui/DiffView';
import { when } from './Commits';
import { RepoHeader, repoHref } from './RepoHeader';

export function DiffModeToggle() {
  const [mode, setMode] = useDiffMode();
  return (
    <div className="diff-tools" role="group" aria-label="Diff layout">
      {(['unified', 'split'] as const).map((m) => (
        <label key={m} className="plain-toggle">
          <input type="radio" name="diff-mode" checked={mode === m} onChange={() => setMode(m)} /> {m === 'unified' ? 'Unified' : 'Side by side'}
        </label>
      ))}
    </div>
  );
}

export function rawHrefFor(slug: string, name: string, rev: string) {
  return (f: FileDiff) => api.rawUrl(slug, name, rev, f.path);
}

export function CommitPage() {
  const { slug = '', name = '', oid = '' } = useParams();
  const q = useQuery({ queryKey: ['commit', slug, name, oid], queryFn: () => api.commit(slug, name, oid) });
  const [mode] = useDiffMode();
  const c = q.data?.commit;
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="commits" />
      {q.error && <p className="on-stone" role="alert">{(q.error as Error).message}</p>}
      {c && (
        <CodeSurface seedKey={`commit:${oid}`}>
          <div className="code-head">
            <span>
              {c.author_name} · {when(c.authored_at)}
            </span>
            <span className="diff-tools">
              {c.parents.map((p) => (
                <Link key={p} className="oid" to={repoHref(slug, name, `commit/${p}`)}>
                  parent {p.slice(0, 10)}
                </Link>
              ))}
              <Link className="oid" to={repoHref(slug, name, 'tree', { rev: c.oid })}>
                Browse files
              </Link>
              <span className="oid">{c.oid}</span>
            </span>
          </div>
          <pre className="commit-message">{c.message}</pre>
        </CodeSurface>
      )}
      {q.data && (
        <>
          <div className="row">
            <span className="notice-line">
              {q.data.diff.files.length} {q.data.diff.files.length === 1 ? 'file' : 'files'} changed{q.data.diff.truncated ? ' (only the first 300 are shown in full)' : ''}
            </span>
            <span className="grow" />
            <DiffModeToggle />
          </div>
          <DiffView files={q.data.diff.files} mode={mode} rawHref={rawHrefFor(slug, name, oid)} />
        </>
      )}
    </div>
  );
}

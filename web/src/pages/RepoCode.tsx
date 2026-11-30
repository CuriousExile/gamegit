import { useQuery } from '@tanstack/react-query';
import { Link, useParams, useSearchParams } from 'react-router';
import { api, type TreeEntry } from '../api';
import { CodeSurface, CodeView } from '../ui/CodeView';
import { RepoHeader, repoHref, useRevSwitch } from './RepoHeader';

function PathCrumbs({ slug, name, rev, path }: { slug: string; name: string; rev?: string; path: string }) {
  const parts = path ? path.split('/') : [];
  return (
    <div className="path-crumbs">
      <Link to={repoHref(slug, name, 'tree', { rev })}>{name}</Link>
      {parts.map((p, i) => {
        const sub = parts.slice(0, i + 1).join('/');
        return (
          <span key={sub}>
            {' / '}
            {i === parts.length - 1 ? <strong>{p}</strong> : <Link to={repoHref(slug, name, 'tree', { rev, path: sub })}>{p}</Link>}
          </span>
        );
      })}
    </div>
  );
}

const README = ['README.md', 'README', 'README.txt', 'readme.md'];

/** Directory listing (directories first) and, at the root, the README as plain text. */
export function TreeListing({ slug, name, rev, path }: { slug: string; name: string; rev?: string; path: string }) {
  const tree = useQuery({ queryKey: ['tree', slug, name, rev ?? '', path], queryFn: () => api.tree(slug, name, rev, path) });
  const entries: TreeEntry[] = tree.data?.entries ?? [];
  const readme = path === '' ? entries.find((e) => e.kind === 'blob' && README.includes(e.name)) : undefined;
  const readmeBlob = useQuery({
    queryKey: ['blob', slug, name, rev ?? '', readme?.name],
    queryFn: () => api.blob(slug, name, rev, readme!.name),
    enabled: !!readme,
  });
  const child = (e: TreeEntry) => (path ? `${path}/${e.name}` : e.name);
  if (tree.error) return <p className="on-stone" role="alert">{(tree.error as Error).message}</p>;
  return (
    <>
      <CodeSurface seedKey={`tree:${slug}/${name}`}>
        <div className="code-head">
          <PathCrumbs slug={slug} name={name} rev={rev} path={path} />
          <Link className="oid" to={repoHref(slug, name, 'commits', { rev, path: path || undefined })}>
            History
          </Link>
        </div>
        <ul className="tree-list" aria-label="Files">
          {entries.map((e) => (
            <li key={e.name}>
              <span className="tree-icon" aria-hidden>
                {e.kind === 'tree' ? '▸' : e.kind === 'submodule' ? '⇲' : '·'}
              </span>
              {e.kind === 'submodule' ? (
                <span title="Submodule">{e.name} @ {e.oid.slice(0, 10)}</span>
              ) : (
                <Link to={repoHref(slug, name, e.kind === 'tree' ? 'tree' : 'blob', { rev, path: child(e) })}>{e.name}</Link>
              )}
            </li>
          ))}
        </ul>
      </CodeSurface>
      {readmeBlob.data?.text !== undefined && (
        <CodeSurface seedKey={`readme:${slug}/${name}`}>
          <div className="code-head">
            <span>{readme?.name}</span>
          </div>
          <pre className="code">{readmeBlob.data.text}</pre>
        </CodeSurface>
      )}
    </>
  );
}

function BlobView({ slug, name, rev, path }: { slug: string; name: string; rev?: string; path: string }) {
  const blob = useQuery({ queryKey: ['blob', slug, name, rev ?? '', path], queryFn: () => api.blob(slug, name, rev, path) });
  if (blob.error) return <p className="on-stone" role="alert">{(blob.error as Error).message}</p>;
  const b = blob.data;
  return (
    <CodeSurface seedKey={`blob:${slug}/${name}`}>
      <div className="code-head">
        <PathCrumbs slug={slug} name={name} rev={rev} path={path} />
        <span className="diff-tools">
          {b && <span>{b.size.toLocaleString()} bytes</span>}
          <Link className="oid" to={repoHref(slug, name, 'commits', { rev, path })}>
            History
          </Link>
          <a className="oid" href={api.rawUrl(slug, name, rev, path)}>
            Raw
          </a>
        </span>
      </div>
      {b?.binary && <div className="diff-placeholder">Binary file — use Raw to download it.</div>}
      {b?.too_large && <div className="diff-placeholder">Too large to display — use Raw to download it.</div>}
      {b?.text !== undefined && <CodeView text={b.text} path={path} />}
    </CodeSurface>
  );
}

export function RepoCodePage({ mode }: { mode: 'tree' | 'blob' }) {
  const { slug = '', name = '' } = useParams();
  const [sp] = useSearchParams();
  const rev = sp.get('rev') || undefined;
  const path = sp.get('path') ?? '';
  const switchRev = useRevSwitch(slug, name, mode, { path: path || undefined });
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="code" rev={rev} onRev={switchRev} />
      {mode === 'tree' ? <TreeListing slug={slug} name={name} rev={rev} path={path} /> : <BlobView slug={slug} name={name} rev={rev} path={path} />}
    </div>
  );
}

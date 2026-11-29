import { useQuery } from '@tanstack/react-query';
import { useNavigate, useParams, useSearchParams } from 'react-router';
import { api } from '../api';
import { useDiffMode } from '../settings';
import { CodeSurface } from '../ui/CodeView';
import { DiffView } from '../ui/DiffView';
import { DiffModeToggle, rawHrefFor } from './Commit';
import { CommitList } from './Commits';
import { RepoHeader, repoHref } from './RepoHeader';

export function BranchPicker({ label, value, slug, name, onChange }: { label: string; value: string; slug: string; name: string; onChange: (v: string) => void }) {
  const branches = useQuery({ queryKey: ['branches', slug, name], queryFn: () => api.branches(slug, name) });
  return (
    <label className="plain-toggle">
      {label}
      <select aria-label={label} className="branch-select" value={value} onChange={(e) => onChange(e.target.value)}>
        <option value="">—</option>
        {branches.data?.map((b) => (
          <option key={b.name} value={b.name}>
            {b.name}
          </option>
        ))}
      </select>
    </label>
  );
}

export function ComparePage() {
  const { slug = '', name = '' } = useParams();
  const [sp] = useSearchParams();
  const nav = useNavigate();
  const base = sp.get('base') ?? '';
  const head = sp.get('head') ?? '';
  const [mode] = useDiffMode();
  const q = useQuery({ queryKey: ['compare', slug, name, base, head], queryFn: () => api.compare(slug, name, base, head), enabled: !!base && !!head });
  const go = (b: string, h: string) => nav(repoHref(slug, name, 'compare', { base: b || undefined, head: h || undefined }));
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="commits" />
      <div className="row">
        <BranchPicker label="Base" value={base} slug={slug} name={name} onChange={(b) => go(b, head)} />
        <BranchPicker label="Compare" value={head} slug={slug} name={name} onChange={(h) => go(base, h)} />
        <span className="grow" />
        <DiffModeToggle />
      </div>
      {q.error && <p className="on-stone" role="alert">{(q.error as Error).message}</p>}
      {q.data && (
        <>
          <CodeSurface seedKey={`compare:${slug}/${name}`}>
            <div className="code-head">
              <span>
                {q.data.commits.length} commits{q.data.merge_base ? '' : ' — no common history'}
              </span>
            </div>
            <CommitList slug={slug} name={name} commits={q.data.commits} />
          </CodeSurface>
          <DiffView files={q.data.diff.files} mode={mode} rawHref={rawHrefFor(slug, name, q.data.head_oid)} />
        </>
      )}
    </div>
  );
}

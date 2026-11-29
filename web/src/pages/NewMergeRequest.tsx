import { useState, type FormEvent } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import { useNavigate, useParams, useSearchParams } from 'react-router';
import { api, ApiError } from '../api';
import { useDiffMode } from '../settings';
import { CodeSurface } from '../ui/CodeView';
import { DiffView } from '../ui/DiffView';
import { DiffModeToggle, rawHrefFor } from './Commit';
import { CommitList } from './Commits';
import { BranchPicker } from './Compare';
import { RepoHeader, repoHref } from './RepoHeader';

export function NewMergeRequestPage() {
  const { slug = '', name = '' } = useParams();
  const [sp, setSp] = useSearchParams();
  const nav = useNavigate();
  const branches = useQuery({ queryKey: ['branches', slug, name], queryFn: () => api.branches(slug, name) });
  const source = sp.get('source') ?? '';
  const target = sp.get('target') ?? branches.data?.find((b) => b.is_default)?.name ?? '';
  const [title, setTitle] = useState('');
  const [description, setDescription] = useState('');
  const [mode] = useDiffMode();
  const preview = useQuery({
    queryKey: ['compare', slug, name, target, source],
    queryFn: () => api.compare(slug, name, target, source),
    enabled: !!source && !!target && source !== target,
  });
  const create = useMutation({
    mutationFn: () => api.createMr(slug, name, { title, description, source_branch: source, target_branch: target }),
    onSuccess: (m) => nav(repoHref(slug, name, `mrs/${m.number}`)),
  });
  const set = (k: 'source' | 'target', v: string) => {
    const next = new URLSearchParams(sp);
    if (v) next.set(k, v);
    else next.delete(k);
    setSp(next, { replace: true });
    if (k === 'source' && !title) setTitle(v.replace(/[-_/]+/g, ' ').trim());
  };
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="mrs" />
      <CodeSurface seedKey={`new-mr:${slug}/${name}`}>
        <form
          className="stack new-mr"
          onSubmit={(e: FormEvent) => {
            e.preventDefault();
            create.mutate();
          }}
        >
          <div className="row">
            <BranchPicker label="Source" value={source} slug={slug} name={name} onChange={(v) => set('source', v)} />
            <span className="notice-line">into</span>
            <BranchPicker label="Target" value={target} slug={slug} name={name} onChange={(v) => set('target', v)} />
          </div>
          <label className="field-block">
            Title
            <input value={title} onChange={(e) => setTitle(e.target.value)} maxLength={200} required />
          </label>
          <label className="field-block">
            Description
            <textarea value={description} onChange={(e) => setDescription(e.target.value)} rows={6} />
          </label>
          <div className="row">
            <button type="submit" className="text-btn primary" disabled={create.isPending || !source || !target || !title.trim()}>
              Open merge request
            </button>
          </div>
          {create.error && <p className="form-error" role="alert">{(create.error as ApiError).message}</p>}
        </form>
      </CodeSurface>
      {preview.error && <p className="on-stone" role="alert">{(preview.error as Error).message}</p>}
      {preview.data && (
        <>
          <CodeSurface seedKey={`new-mr-commits:${slug}/${name}`}>
            <div className="code-head">
              <span>{preview.data.commits.length} commits</span>
            </div>
            <CommitList slug={slug} name={name} commits={preview.data.commits} />
          </CodeSurface>
          <div className="row">
            <span className="grow" />
            <DiffModeToggle />
          </div>
          <DiffView files={preview.data.diff.files} mode={mode} rawHref={rawHrefFor(slug, name, preview.data.head_oid)} />
        </>
      )}
    </div>
  );
}

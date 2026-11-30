import { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useParams, useSearchParams } from 'react-router';
import { api, ApiError, type Blocker, type Comment, type FileDiff, type MergeMethod, type Mr, type NewComment, type Side } from '../api';
import { useDiffMode } from '../settings';
import { renderText } from '../text';
import { CodeSurface } from '../ui/CodeView';
import { DiffView, fileAnchor } from '../ui/DiffView';
import { Ribbon } from '../ui/Ribbon';
import { ScoreBreakdown } from '../ui/ScoreBreakdown';
import { DiffModeToggle, rawHrefFor } from './Commit';
import { CommitList, when } from './Commits';
import { Composer, Thread, threads, type ThreadActions } from './mrThreads';
import { RepoHeader, repoHref } from './RepoHeader';
import { QuestsPanel, RewardsPanel } from './mrGame';
import { Select } from '../ui/Select';
import { UserLink } from '../ui/Avatar';

type Tab = 'overview' | 'changes' | 'commits' | 'score';
const TABS: [Tab, string][] = [
  ['overview', 'Overview'],
  ['changes', 'Changes'],
  ['commits', 'Commits'],
  ['score', 'Score'],
];

export function blockerText(b: Blocker): string {
  switch (b.kind) {
    case 'not_open':
      return 'This merge request is not open.';
    case 'source_missing':
      return 'The source branch was deleted.';
    case 'target_missing':
      return 'The target branch does not exist.';
    case 'approvals':
      return `Needs ${b.need} approval${b.need === 1 ? '' : 's'} (has ${b.have}).`;
    case 'conflicts':
      return 'The branches conflict in:';
    case 'no_merge_base':
      return 'The branches no longer share any history.';
    case 'method_unavailable':
      return `The ${b.method} method is disabled for this project.`;
  }
}

function errorText(e: unknown): string | undefined {
  if (!e) return undefined;
  if (e instanceof ApiError && e.details?.blockers?.length) return e.details.blockers.map(blockerText).join(' ');
  return (e as Error).message;
}

function Approvals({ mr, meId, slug, name }: { mr: Mr; meId?: number; slug: string; name: string }) {
  const qc = useQueryClient();
  const mine = mr.approvals.find((a) => a.user?.id === meId && !a.stale);
  const act = useMutation({
    mutationFn: () => (mine ? api.unapprove(slug, name, mr.number) : api.approve(slug, name, mr.number, mr.head_oid)),
    onSuccess: (m) => qc.setQueryData(['mr', slug, name, mr.number, 'mr'], m),
    // The MR moved since this page loaded: show the new head before approving again.
    onError: () => qc.invalidateQueries({ queryKey: ['mr', slug, name, mr.number] }),
  });
  return (
    <section className="panel" aria-label="Approvals">
      <h3>Approvals</h3>
      {mr.approvals.length === 0 && <p className="muted">No approvals yet.</p>}
      <ul className="plain-list">
        {mr.approvals.map((a) => (
          <li key={a.user?.id ?? a.created_at} className={a.stale ? 'stale' : ''}>
            <UserLink user={a.user} /> {a.stale ? '— approved an older version' : 'approved'}
          </li>
        ))}
      </ul>
      {mr.can.approve && (
        <button type="button" className="text-btn primary" disabled={act.isPending} onClick={() => act.mutate()}>
          {mine ? 'Revoke approval' : 'Approve'}
        </button>
      )}
      {act.error && <p className="form-error" role="alert">{errorText(act.error)}</p>}
    </section>
  );
}

function MergeWidget({ mr, slug, name }: { mr: Mr; slug: string; name: string }) {
  const qc = useQueryClient();
  const settings = useQuery({ queryKey: ['settings', slug], queryFn: () => api.settings(slug) });
  const methods = settings.data?.merge_methods ?? [];
  const [choice, setChoice] = useState<MergeMethod | ''>('');
  const method = choice && methods.includes(choice) ? choice : methods[0];
  const [message, setMessage] = useState('');
  const merge = useMutation({
    mutationFn: () => api.merge(slug, name, mr.number, method!, method === 'squash' && message.trim() ? message : undefined),
    onSuccess: (m) => {
      qc.setQueryData(['mr', slug, name, mr.number, 'mr'], m);
      qc.invalidateQueries({ queryKey: ['mr', slug, name, mr.number] });
    },
  });
  if (mr.state !== 'open') return null;
  const { blockers, conflicts } = mr.mergeability;
  return (
    <section className="panel merge-widget" aria-label="Merge">
      <h3>Merge</h3>
      {blockers.length > 0 && (
        <ul className="blockers">
          {blockers.map((b, i) => (
            <li key={i}>
              {blockerText(b)}
              {b.kind === 'conflicts' && (
                <ul aria-label="Conflicting files" className="conflicts">
                  {conflicts.map((p) => (
                    <li key={p}>{p}</li>
                  ))}
                </ul>
              )}
            </li>
          ))}
        </ul>
      )}
      {blockers.length === 0 && <p>Ready to merge.</p>}
      <div className="row">
        <label className="field-inline">
          Method{' '}
          <Select<MergeMethod | ''>
            label="Merge method"
            value={method ?? ''}
            onChange={(v) => v && setChoice(v)}
            options={methods.map((m) => ({ value: m, label: m === 'merge' ? 'Merge commit' : m === 'squash' ? 'Squash' : 'Fast-forward' }))}
          />
        </label>
        <button type="button" className="text-btn primary" disabled={!mr.mergeability.can_merge || !mr.can.merge || !method || merge.isPending} onClick={() => merge.mutate()}>
          Merge
        </button>
      </div>
      {method === 'squash' && (
        <label className="field-block">
          Squash commit message
          <textarea value={message} onChange={(e) => setMessage(e.target.value)} rows={3} placeholder={mr.title} />
        </label>
      )}
      {merge.error && <p className="form-error" role="alert">{errorText(merge.error)}</p>}
    </section>
  );
}

function useThreadActions(slug: string, name: string, mr: Mr) {
  const qc = useQueryClient();
  const refresh = () => qc.invalidateQueries({ queryKey: ['mr', slug, name, mr.number] });
  const run = useMutation({ mutationFn: (f: () => Promise<unknown>) => f(), onSuccess: refresh });
  const actions: ThreadActions = {
    reply: (root, body) => run.mutate(() => api.addComment(slug, name, mr.number, { body, parent_id: root.id })),
    resolve: (root, resolved) => run.mutate(() => api.resolve(slug, name, mr.number, root.id, resolved)),
    apply: (root) => run.mutate(() => api.applySuggestion(slug, name, mr.number, root.id, mr.head_oid)),
    remove: (c) => run.mutate(() => api.deleteComment(slug, name, mr.number, c.id)),
    busy: run.isPending,
  };
  return { actions, error: errorText(run.error), add: (c: NewComment) => run.mutateAsync(() => api.addComment(slug, name, mr.number, c)) };
}

interface Anchor {
  path: string;
  side: Side;
  line: number;
  start?: number;
  lines: string[];
}

function linesOf(file: FileDiff, side: Side, from: number, to: number): string[] {
  const out: string[] = [];
  for (const h of file.hunks)
    for (const l of h.lines) {
      const n = side === 'new' ? (l.kind === 'del' ? null : l.new) : l.kind === 'add' ? null : l.old;
      if (n !== null && n >= from && n <= to) out.push(l.text);
    }
  return out;
}

function Changes({ slug, name, mr, comments, me }: { slug: string; name: string; mr: Mr; comments: Comment[]; me?: { id: number; username: string; display_name: string } }) {
  const diff = useQuery({ queryKey: ['mr', slug, name, mr.number, 'diff', mr.head_oid, mr.base_oid], queryFn: () => api.mrDiff(slug, name, mr.number) });
  const [mode] = useDiffMode();
  const [anchor, setAnchor] = useState<Anchor | null>(null);
  const { actions, error, add } = useThreadActions(slug, name, mr);
  const [postError, setPostError] = useState<string>();
  const all = threads(comments);
  return (
    <>
      <div className="row">
        <span className="notice-line">{diff.data ? `${diff.data.files.length} ${diff.data.files.length === 1 ? 'file' : 'files'} changed` : ''}</span>
        <span className="grow" />
        <DiffModeToggle />
      </div>
      {error && <p className="form-error" role="alert">{error}</p>}
      {diff.error && <p className="on-stone" role="alert">{(diff.error as Error).message}</p>}
      {diff.data && (
        <DiffView
          files={diff.data.files}
          mode={mode}
          rawHref={rawHrefFor(slug, name, mr.head_oid)}
          onLineAction={
            mr.can.comment
              ? (file, line, side, start) => setAnchor({ path: file.path, side, line, start, lines: linesOf(file, side, start ?? line, line) })
              : undefined
          }
          renderLineExtras={(file, line, side) => {
            const here = all.filter((t) => t.root.path === file.path && t.root.side === side && t.root.line === line);
            const composing = anchor && anchor.path === file.path && anchor.side === side && anchor.line === line;
            if (!here.length && !composing) return null;
            return (
              <>
                {here.map((t) => (
                  <Thread key={t.root.id} root={t.root} replies={t.replies} mr={mr} me={me} actions={actions} />
                ))}
                {composing && (
                  <Composer
                    label={`Comment on ${anchor.path} line ${anchor.start && anchor.start !== anchor.line ? `${anchor.start}-` : ''}${anchor.line}`}
                    suggestLines={anchor.side === 'new' ? anchor.lines : undefined}
                    error={postError}
                    onCancel={() => setAnchor(null)}
                    onSubmit={async (body) => {
                      try {
                        await add({ body, path: anchor.path, side: anchor.side, line: anchor.line, ...(anchor.start && anchor.start !== anchor.line ? { line_start: anchor.start } : {}) });
                        setAnchor(null);
                        setPostError(undefined);
                      } catch (e) {
                        setPostError(errorText(e));
                      }
                    }}
                  />
                )}
              </>
            );
          }}
        />
      )}
    </>
  );
}

function Overview({ slug, name, mr, comments, me }: { slug: string; name: string; mr: Mr; comments: Comment[]; me?: { id: number; username: string; display_name: string } }) {
  const { actions, error, add } = useThreadActions(slug, name, mr);
  const all = threads(comments);
  const changesLink = (c: Comment) => `${repoHref(slug, name, `mrs/${mr.number}`, { tab: 'changes' })}#${fileAnchor(c.path!, c.line!)}`;
  return (
    <div className="mr-overview">
      <div className="mr-main">
        <CodeSurface seedKey={`mr-desc:${slug}/${name}/${mr.number}`}>
          <div className="text-body">{mr.description.trim() ? renderText(mr.description) : <p className="muted">No description.</p>}</div>
        </CodeSurface>
        <h3 className="notice-line">Discussion</h3>
        {error && <p className="form-error" role="alert">{error}</p>}
        {all.map((t) => (
          <Thread
            key={t.root.id}
            root={t.root}
            replies={t.replies}
            mr={mr}
            me={me}
            actions={actions}
            showAnchor={
              t.root.path && (
                <div className="thread-anchor">
                  <Link to={changesLink(t.root)}>
                    {t.root.path}:{t.root.line}
                  </Link>
                  {t.root.context && <pre className="code">{t.root.context}</pre>}
                </div>
              )
            }
          />
        ))}
        {mr.can.comment && <Composer label="New comment" onSubmit={(body) => add({ body })} />}
      </div>
      <aside className="mr-side">
        <RewardsPanel mr={mr} />
        <QuestsPanel mr={mr} slug={slug} />
        <Approvals mr={mr} meId={me?.id} slug={slug} name={name} />
        {mr.can.merge && <MergeWidget mr={mr} slug={slug} name={name} />}
      </aside>
    </div>
  );
}

export function MergeRequestPage() {
  const { slug = '', name = '', number = '' } = useParams();
  const n = Number(number);
  const [sp] = useSearchParams();
  const tab = (TABS.find(([t]) => t === sp.get('tab'))?.[0] ?? 'overview') as Tab;
  const qc = useQueryClient();
  const key = ['mr', slug, name, n];
  const mrQ = useQuery({ queryKey: [...key, 'mr'], queryFn: () => api.mr(slug, name, n) });
  const scoreQ = useQuery({
    queryKey: [...key, 'score', mrQ.data?.head_oid, mrQ.data?.state],
    queryFn: () => api.mrScore(slug, name, n),
    enabled: !!mrQ.data,
    refetchInterval: (q) => (q.state.data?.status === 'pending' ? 5000 : false),
  });
  const commentsQ = useQuery({ queryKey: [...key, 'comments'], queryFn: () => api.comments(slug, name, n), enabled: !!mrQ.data });
  const commitsQ = useQuery({ queryKey: [...key, 'commits', mrQ.data?.head_oid], queryFn: () => api.mrCommits(slug, name, n), enabled: tab === 'commits' && !!mrQ.data });
  const me = useQuery({ queryKey: ['me'], queryFn: api.me });
  const close = useMutation({
    mutationFn: (state: 'open' | 'closed') => api.updateMr(slug, name, n, { state }),
    onSuccess: () => qc.invalidateQueries({ queryKey: key }),
  });
  if (mrQ.error) return <p className="on-stone" role="alert">{(mrQ.error as Error).message}</p>;
  const mr = mrQ.data;
  const score = scoreQ.data;
  const badge = mr?.merge_method === 'push' ? 'no XP' : score?.status === 'ready' ? `⚔ ${score.points} pts` : score?.status === 'pending' || !score ? 'scoring…' : score.status === 'too_large' ? 'too large to score' : '—';
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="mrs" />
      {mr && (
        <>
          <header className="mr-head">
            <Ribbon seedKey={`mr-state:${mr.state}`} color={mr.state === 'open' ? 'green' : mr.state === 'merged' ? 'blue' : 'red'} className="mr-state">
              {mr.state === 'open' ? 'Open' : mr.state === 'merged' ? 'Merged' : 'Closed'}
            </Ribbon>
            <h1 className="mr-title">
              {mr.title} <span className="muted">!{mr.number}</span>
            </h1>
            <span className="score-badge" title="Score of this merge request">
              {badge}
            </span>
            <div className="mr-meta notice-line">
              <code>{mr.source_branch}</code> → <code>{mr.target_branch}</code> · opened by <UserLink user={mr.author} size={16} /> {when(mr.created_at)}
              {mr.state === 'merged' && mr.merged_by && (
                <>
                  {' '}
                  · merged by <UserLink user={mr.merged_by} size={16} />
                </>
              )}
            </div>
            {mr.can.edit && mr.state !== 'merged' && (
              <button type="button" className="text-btn" disabled={close.isPending} onClick={() => close.mutate(mr.state === 'open' ? 'closed' : 'open')}>
                {mr.state === 'open' ? 'Close' : 'Reopen'}
              </button>
            )}
            {close.error && <p className="form-error" role="alert">{errorText(close.error)}</p>}
          </header>
          <nav className="repo-tabs mr-tabs" aria-label="Merge request">
            {TABS.map(([t, label]) => (
              <Link key={t} to={repoHref(slug, name, `mrs/${n}`, { tab: t === 'overview' ? undefined : t })} className={`repo-tab ${tab === t ? 'active' : ''}`} aria-current={tab === t ? 'page' : undefined}>
                {label}
              </Link>
            ))}
          </nav>
          {tab === 'overview' && <Overview slug={slug} name={name} mr={mr} comments={commentsQ.data ?? []} me={me.data} />}
          {tab === 'changes' && <Changes slug={slug} name={name} mr={mr} comments={commentsQ.data ?? []} me={me.data} />}
          {tab === 'commits' && (
            <CodeSurface seedKey={`mr-commits:${slug}/${name}/${n}`}>
              <CommitList slug={slug} name={name} commits={commitsQ.data ?? []} />
            </CodeSurface>
          )}
          {tab === 'score' && score && (
            <CodeSurface seedKey={`mr-score:${slug}/${name}/${n}`}>
              <ScoreBreakdown
                score={score}
                mergeMethod={mr.merge_method}
                changesHref={(p, l) => `${repoHref(slug, name, `mrs/${n}`, { tab: 'changes' })}#${fileAnchor(p, l)}`}
              />
            </CodeSurface>
          )}
        </>
      )}
    </div>
  );
}

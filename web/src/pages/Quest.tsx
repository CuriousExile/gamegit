import { Fragment, useState, type FormEvent, type ReactNode } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useParams } from 'react-router';
import { api, ApiError, type Issue, type IssueComment, type IssueEvent } from '../api';
import { renderText } from '../text';
import { fmtGold, Gold } from '../ui/Gold';
import { LabelChip } from '../ui/LabelChip';
import { when } from './Commits';
import { questHref } from './Quests';

function eventText(e: IssueEvent): string {
  const amount = typeof e.data.amount === 'number' ? fmtGold(e.data.amount) : '';
  switch (e.kind) {
    case 'opened':
      return 'opened the quest';
    case 'claimed':
      return 'claimed the quest';
    case 'unclaimed':
      return 'unassigned the quest';
    case 'assigned':
      return 'assigned the quest';
    case 'funded':
      return `added ${amount} to the bounty`;
    case 'refunded':
      return `refunded ${amount} to the funders`;
    case 'closed':
      return 'closed the quest';
    case 'reopened':
      return 'reopened the quest';
    case 'resolved':
      return 'resolved the quest with a merge';
    case 'paid':
      return 'was paid the bounty';
    case 'reversed':
      return 'the resolving merge was reverted: the quest is open again';
    default:
      return e.kind;
  }
}

function errorText(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.code === 'insufficient_gold') return 'Your budget does not cover that.';
    if (e.code === 'claimed') return 'Someone else claimed this quest first.';
    if (e.code === 'resolved') return 'A merge resolved this quest. It reopens only if that merge is reverted.';
    return e.message;
  }
  return String(e);
}

function Timeline({ issue, comments }: { issue: Issue; comments: IssueComment[] }) {
  type Item = { at: string; key: string; node: ReactNode };
  const items: Item[] = [
    ...issue.events.map((e, i) => ({
      at: e.at,
      key: `e${i}`,
      node: (
        <li className="event">
          <strong>{e.actor?.display_name ?? 'Gamegit'}</strong> {eventText(e)} <span className="commit-meta">{when(e.at)}</span>
        </li>
      ),
    })),
    ...comments.map((c) => ({
      at: c.created_at,
      key: `c${c.id}`,
      node: (
        <li className="thread">
          <div className="comment-head">
            <strong className="comment-author">{c.author?.display_name ?? 'someone'}</strong>
            <span className="commit-meta">{when(c.created_at)}</span>
          </div>
          <div className="comment-body">{c.deleted ? <em>deleted</em> : renderText(c.body)}</div>
        </li>
      ),
    })),
  ].sort((a, b) => a.at.localeCompare(b.at));
  return (
    <ol className="plain-list timeline" aria-label="Activity">
      {items.map((i) => (
        <Fragment key={i.key}>{i.node}</Fragment>
      ))}
    </ol>
  );
}

export function QuestPage() {
  const { slug = '', number = '' } = useParams();
  const n = Number(number);
  const qc = useQueryClient();
  const key = ['issue', slug, n];
  const q = useQuery({ queryKey: key, queryFn: () => api.issue(slug, n) });
  const comments = useQuery({ queryKey: [...key, 'comments'], queryFn: () => api.issueComments(slug, n) });
  const purse = useQuery({ queryKey: ['purse'], queryFn: () => api.purse(), enabled: !!q.data?.can.fund });
  const labels = useQuery({ queryKey: ['labels', slug], queryFn: () => api.labels(slug), enabled: !!q.data?.can.assign });
  const milestones = useQuery({ queryKey: ['milestones', slug], queryFn: () => api.milestones(slug), enabled: !!q.data?.can.assign });
  const members = useQuery({ queryKey: ['members', slug], queryFn: () => api.members(slug), enabled: !!q.data?.can.assign });
  const [amount, setAmount] = useState('');
  const [body, setBody] = useState('');
  const done = (i: Issue) => {
    qc.setQueryData(key, i);
    qc.invalidateQueries({ queryKey: ['issues', slug] });
    qc.invalidateQueries({ queryKey: ['purse'] });
  };
  const act = useMutation({ mutationFn: (f: () => Promise<Issue>) => f(), onSuccess: done });
  const fund = useMutation({
    mutationFn: () => api.fund(slug, n, Number(amount)),
    onSuccess: (i) => {
      setAmount('');
      done(i);
    },
  });
  const comment = useMutation({
    mutationFn: () => api.addIssueComment(slug, n, body),
    onSuccess: () => {
      setBody('');
      qc.invalidateQueries({ queryKey: [...key, 'comments'] });
    },
  });
  if (q.error) return <p className="on-stone" role="alert">{(q.error as Error).message}</p>;
  const i = q.data;
  if (!i) return null;
  const share = (i.reviewer_share_permille / 10).toFixed(i.reviewer_share_permille % 10 ? 1 : 0);
  return (
    <div className="repo-page">
      <p className="crumbs on-stone">
        <Link to={questHref(slug)}>Quests</Link>
      </p>
      <div className="mr-head">
        <h1 className="mr-title">
          #{i.number} {i.title}
        </h1>
        <span className={`badge state-${i.state}`}>{i.state === 'open' ? (i.assignee ? 'claimed' : 'open') : 'closed'}</span>
        {i.labels.map((l) => (
          <LabelChip key={l.id} label={l} />
        ))}
      </div>
      <div className="mr-overview">
        <div className="mr-main">
          <div className="text-body">{i.description.trim() ? renderText(i.description) : <em>No description.</em>}</div>
          {i.closed_by_mr && (
            <p className="panel">
              Resolved by{' '}
              <Link to={`/p/${encodeURIComponent(slug)}/r/${encodeURIComponent(i.closed_by_mr.repo)}/mrs/${i.closed_by_mr.number}`}>
                {i.closed_by_mr.repo}!{i.closed_by_mr.number} {i.closed_by_mr.title}
              </Link>
            </p>
          )}
          {i.linked_mrs.length > 0 && (
            <section className="panel" aria-label="Merge requests">
              <h3>Merge requests that close this quest</h3>
              <ul className="plain-list">
                {i.linked_mrs.map((m) => (
                  <li key={`${m.repo}!${m.number}`}>
                    <Link to={`/p/${encodeURIComponent(slug)}/r/${encodeURIComponent(m.repo)}/mrs/${m.number}`}>
                      {m.repo}!{m.number} {m.title}
                    </Link>{' '}
                    <span className="commit-meta">({m.state})</span>
                  </li>
                ))}
              </ul>
            </section>
          )}
          <section className="panel">
            <h3>Activity</h3>
            <Timeline issue={i} comments={comments.data ?? []} />
            {i.can.comment && (
              <form
                className="composer"
                onSubmit={(e: FormEvent) => {
                  e.preventDefault();
                  comment.mutate();
                }}
              >
                <label className="field-block">
                  Comment
                  <textarea rows={4} value={body} onChange={(e) => setBody(e.target.value)} />
                </label>
                <div className="composer-tools">
                  <button className="text-btn primary" type="submit" disabled={!body.trim() || comment.isPending}>
                    Comment
                  </button>
                </div>
                {comment.error && <p className="form-error" role="alert">{errorText(comment.error)}</p>}
              </form>
            )}
          </section>
        </div>
        <aside className="mr-side">
          <section className="panel" aria-label="Bounty">
            <h3>Bounty</h3>
            <p className="bounty-amount">{i.bounty > 0 ? <Gold amount={i.bounty} /> : 'No gold on this quest yet.'}</p>
            <p className="commit-meta">Reviewers share {share} % of it.</p>
            {i.funders.length > 0 && (
              <ul className="plain-list">
                {i.funders.map((f, k) => (
                  <li key={k}>
                    {f.user?.display_name ?? 'someone'}: {fmtGold(f.amount)}
                  </li>
                ))}
              </ul>
            )}
            {i.can.fund && (
              <form
                className="stack"
                onSubmit={(e: FormEvent) => {
                  e.preventDefault();
                  fund.mutate();
                }}
              >
                {purse.data?.budget != null && <p>Your budget: {fmtGold(purse.data.budget)}</p>}
                <label className="field-block">
                  Add gold
                  <input type="number" min={1} step={1} value={amount} onChange={(e) => setAmount(e.target.value)} />
                </label>
                <div>
                  <button className="text-btn primary" type="submit" disabled={!(Number(amount) >= 1) || fund.isPending}>
                    Add to bounty
                  </button>
                </div>
                {fund.error && <p className="form-error" role="alert">{errorText(fund.error)}</p>}
              </form>
            )}
          </section>
          <section className="panel" aria-label="Assignee">
            <h3>Assignee</h3>
            <p>{i.assignee ? i.assignee.display_name : 'Nobody has claimed this quest.'}</p>
            {i.can.claim && (
              <button className="text-btn primary" onClick={() => act.mutate(() => api.claim(slug, n))}>
                Claim this quest
              </button>
            )}
            {i.can.unclaim && (
              <button className="text-btn" onClick={() => act.mutate(() => api.unclaim(slug, n))}>
                Unassign
              </button>
            )}
            {i.can.assign && members.data && (
              <label className="field-block">
                Assign to
                <select
                  className="branch-select"
                  value={i.assignee?.username ?? ''}
                  onChange={(e) => act.mutate(() => api.updateIssue(slug, n, { assignee: e.target.value || null }))}
                >
                  <option value="">Nobody</option>
                  {members.data
                    .filter((m) => m.role !== 'guest' && m.role !== 'reporter')
                    .map((m) => (
                      <option key={m.user.id} value={m.user.username}>
                        {m.user.display_name}
                      </option>
                    ))}
                </select>
              </label>
            )}
          </section>
          {i.can.assign && (
            <section className="panel" aria-label="Labels and milestone">
              <h3>Labels</h3>
              {labels.data?.map((l) => (
                <label key={l.id} className="field-inline">
                  <input
                    type="checkbox"
                    checked={i.labels.some((x) => x.id === l.id)}
                    onChange={(e) => {
                      const ids = i.labels.map((x) => x.id).filter((x) => x !== l.id);
                      act.mutate(() => api.updateIssue(slug, n, { labels: e.target.checked ? [...ids, l.id] : ids }));
                    }}
                  />
                  <LabelChip label={l} />
                </label>
              ))}
              {labels.data?.length === 0 && <p className="commit-meta">No labels yet (project settings).</p>}
              <label className="field-block">
                Milestone
                <select
                  className="branch-select"
                  value={i.milestone?.id ?? ''}
                  onChange={(e) => act.mutate(() => api.updateIssue(slug, n, { milestone: e.target.value ? Number(e.target.value) : null }))}
                >
                  <option value="">None</option>
                  {milestones.data?.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.title}
                    </option>
                  ))}
                </select>
              </label>
            </section>
          )}
          {!i.can.assign && i.milestone && (
            <section className="panel">
              <h3>Milestone</h3>
              <p>{i.milestone.title}</p>
            </section>
          )}
          {(i.can.close || i.can.reopen) && (
            <section className="panel">
              {i.can.close && (
                <button className="text-btn" onClick={() => act.mutate(() => api.updateIssue(slug, n, { state: 'closed' }))}>
                  {i.bounty > 0 ? 'Cancel quest and refund the bounty' : 'Close quest'}
                </button>
              )}
              {i.can.reopen && (
                <button className="text-btn" onClick={() => act.mutate(() => api.updateIssue(slug, n, { state: 'open' }))}>
                  Reopen quest
                </button>
              )}
            </section>
          )}
          {act.error && <p className="form-error" role="alert">{errorText(act.error)}</p>}
        </aside>
      </div>
    </div>
  );
}

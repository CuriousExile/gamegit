import { useQuery } from '@tanstack/react-query';
import { Link, useParams, useSearchParams } from 'react-router';
import { api, type Column, type IssueSummary } from '../api';
import { Gold } from '../ui/Gold';
import { LabelChip } from '../ui/LabelChip';
import { when } from './Commits';

export const COLUMNS: [Column, string][] = [
  ['open', 'Open'],
  ['claimed', 'Claimed'],
  ['in_review', 'In review'],
  ['done', 'Done'],
];

const STATES: [string, string][] = [
  ['open', 'Open'],
  ['closed', 'Closed'],
  ['all', 'All'],
];

export const questHref = (slug: string, n?: number | string) => `/p/${encodeURIComponent(slug)}/quests${n === undefined ? '' : `/${n}`}`;

function QuestRow({ slug, q }: { slug: string; q: IssueSummary }) {
  return (
    <li>
      <span>
        <Link className="commit-title" to={questHref(slug, q.number)}>
          {q.title}
        </Link>{' '}
        {q.labels.map((l) => (
          <LabelChip key={l.id} label={l} />
        ))}
        <div className="commit-meta">
          #{q.number} · opened by {q.author?.display_name ?? 'someone'} {when(q.created_at)}
          {q.milestone && ` · ${q.milestone.title}`}
          {q.assignee ? ` · claimed by ${q.assignee.display_name}` : q.state === 'open' ? ' · unclaimed' : ''}
        </div>
      </span>
      <span className="commit-meta">{q.state}</span>
      <span>{q.bounty > 0 ? <Gold amount={q.bounty} /> : <span className="commit-meta">no bounty</span>}</span>
    </li>
  );
}

export function QuestsPage() {
  const { slug = '' } = useParams();
  const [sp, setSp] = useSearchParams();
  const view = sp.get('view') === 'board' ? 'board' : 'list';
  const state = view === 'board' ? 'all' : (STATES.find(([s]) => s === sp.get('state'))?.[0] ?? 'open');
  const filter = {
    state,
    label: sp.get('label') ?? undefined,
    milestone: sp.get('milestone') ?? undefined,
    assignee: sp.get('assignee') ?? undefined,
    q: sp.get('q') ?? undefined,
  };
  const project = useQuery({ queryKey: ['project', slug], queryFn: () => api.project(slug) });
  const labels = useQuery({ queryKey: ['labels', slug], queryFn: () => api.labels(slug) });
  const milestones = useQuery({ queryKey: ['milestones', slug], queryFn: () => api.milestones(slug) });
  const list = useQuery({ queryKey: ['issues', slug, filter], queryFn: () => api.issues(slug, filter) });
  const set = (k: string, v: string | undefined) => {
    const next = new URLSearchParams(sp);
    if (v) next.set(k, v);
    else next.delete(k);
    setSp(next);
  };
  const tabHref = (params: Record<string, string | undefined>) => {
    const next = new URLSearchParams(sp);
    for (const [k, v] of Object.entries(params)) {
      if (v) next.set(k, v);
      else next.delete(k);
    }
    const s = next.toString();
    return `${questHref(slug)}${s ? `?${s}` : ''}`;
  };
  if (project.error) return <p className="on-stone" role="alert">This project does not exist or you are not a member.</p>;
  const issues = list.data ?? [];
  return (
    <div className="repo-page">
      <div className="repo-head">
        <h1 className="mr-title">
          <Link to={`/p/${encodeURIComponent(slug)}`}>{project.data?.name ?? slug}</Link> · Quests
        </h1>
        <nav className="repo-tabs" aria-label="View">
          <Link to={tabHref({ view: undefined })} className={`repo-tab ${view === 'list' ? 'active' : ''}`} aria-current={view === 'list' ? 'page' : undefined}>
            List
          </Link>
          <Link to={tabHref({ view: 'board' })} className={`repo-tab ${view === 'board' ? 'active' : ''}`} aria-current={view === 'board' ? 'page' : undefined}>
            Board
          </Link>
        </nav>
        <span className="grow" />
        {project.data && project.data.role !== 'guest' && (
          <Link className="text-btn primary" to={`${questHref(slug)}/new`}>
            New quest
          </Link>
        )}
      </div>
      <div className="filters">
        {view === 'list' && (
          <nav className="repo-tabs" aria-label="State">
            {STATES.map(([s, label]) => (
              <Link key={s} to={tabHref({ state: s === 'open' ? undefined : s })} className={`repo-tab ${state === s ? 'active' : ''}`} aria-current={state === s ? 'page' : undefined}>
                {label}
              </Link>
            ))}
          </nav>
        )}
        <label className="field-inline filter-label">
          Label
          <select className="branch-select" aria-label="Label" value={filter.label ?? ''} onChange={(e) => set('label', e.target.value || undefined)}>
            <option value="">All labels</option>
            {labels.data?.map((l) => (
              <option key={l.id} value={l.name}>
                {l.name}
              </option>
            ))}
          </select>
        </label>
        <label className="field-inline filter-label">
          Milestone
          <select className="branch-select" aria-label="Milestone" value={filter.milestone ?? ''} onChange={(e) => set('milestone', e.target.value || undefined)}>
            <option value="">All milestones</option>
            {milestones.data?.map((m) => (
              <option key={m.id} value={String(m.id)}>
                {m.title}
              </option>
            ))}
          </select>
        </label>
        <form
          className="field-inline filter-label"
          role="search"
          onSubmit={(e) => {
            e.preventDefault();
            set('q', String(new FormData(e.currentTarget).get('q') ?? '').trim() || undefined);
          }}
        >
          <input className="branch-select" name="q" aria-label="Search titles" placeholder="Search titles" defaultValue={filter.q ?? ''} />
          <button className="text-btn" type="submit">
            Search
          </button>
        </form>
      </div>
      {list.error && <p className="on-stone" role="alert">{(list.error as Error).message}</p>}
      {view === 'list' ? (
        <div className="panel">
          <ul className="commit-list">
            {issues.map((q) => (
              <QuestRow key={q.number} slug={slug} q={q} />
            ))}
          </ul>
          {list.data && issues.length === 0 && <div className="diff-placeholder">No quests here.</div>}
        </div>
      ) : (
        <div className="board-columns">
          {COLUMNS.map(([c, label]) => {
            const cards = issues.filter((q) => q.column === c);
            return (
              <section key={c} className="board-column panel" aria-label={label}>
                <h2>
                  {label} <span className="commit-meta">({cards.length})</span>
                </h2>
                <ul className="plain-list">
                  {cards.map((q) => (
                    <li key={q.number} className="quest-card">
                      <Link to={questHref(slug, q.number)}>
                        #{q.number} {q.title}
                      </Link>
                      <div className="commit-meta">
                        {q.labels.map((l) => (
                          <LabelChip key={l.id} label={l} />
                        ))}
                        {q.assignee && <span> {q.assignee.display_name}</span>}
                      </div>
                      {q.bounty > 0 && <Gold amount={q.bounty} />}
                    </li>
                  ))}
                </ul>
              </section>
            );
          })}
        </div>
      )}
    </div>
  );
}

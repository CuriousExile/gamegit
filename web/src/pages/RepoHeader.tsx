import { useQuery } from '@tanstack/react-query';
import { Link, useNavigate } from 'react-router';
import { api, qs } from '../api';
import { usePlainMode } from '../settings';
import { Ribbon } from '../ui/Ribbon';
import { Select } from '../ui/Select';

export type RepoTab = 'code' | 'commits' | 'mrs' | 'leaderboard';

/** `/p/<slug>/r/<name>/<page>?rev=…&path=…` with every value encoded. */
export function repoHref(slug: string, name: string, page: string, params: Record<string, string | number | undefined> = {}) {
  return `/p/${encodeURIComponent(slug)}/r/${encodeURIComponent(name)}${page ? `/${page}` : ''}${qs(params)}`;
}

/** Breadcrumbs, tabs, branch switcher and the plain-mode switch shared by repository pages. */
export function RepoHeader({
  slug,
  name,
  tab,
  rev,
  onRev,
}: {
  slug: string;
  name: string;
  tab: RepoTab;
  rev?: string;
  /** Called with the chosen branch; omitted when the page has no branch context. */
  onRev?: (branch: string) => void;
}) {
  const branches = useQuery({ queryKey: ['branches', slug, name], queryFn: () => api.branches(slug, name) });
  const [plain, setPlain] = usePlainMode();
  const def = branches.data?.find((b) => b.is_default)?.name;
  const current = rev || def || '';
  const known = branches.data?.some((b) => b.name === current);
  const tabs: [RepoTab, string, string][] = [
    ['code', 'Code', repoHref(slug, name, 'tree', { rev })],
    ['commits', 'Commits', repoHref(slug, name, 'commits', { rev })],
    ['mrs', 'Merge requests', repoHref(slug, name, 'mrs')],
    ['leaderboard', 'Leaderboard', repoHref(slug, name, 'leaderboard')],
  ];
  return (
    <div className="repo-head">
      <div className="crumbs on-stone">
        <Link to={`/p/${encodeURIComponent(slug)}`}>{slug}</Link> / <Link to={repoHref(slug, name, 'tree', { rev })}>{name}</Link>
      </div>
      <Ribbon seedKey={`repo-ribbon:${slug}/${name}`} color="blue" className="repo-ribbon">
        {name}
      </Ribbon>
      <nav className="repo-tabs" aria-label="Repository">
        {tabs.map(([key, label, href]) => (
          <Link key={key} to={href} className={`repo-tab ${tab === key ? 'active' : ''}`} aria-current={tab === key ? 'page' : undefined}>
            {label}
          </Link>
        ))}
      </nav>
      <div className="head-tools">
        {onRev && branches.data && branches.data.length > 0 && (
          <Select
            label="Branch"
            className="mono-select"
            value={current}
            onChange={onRev}
            options={[
              ...(!known && current ? [{ value: current, label: current.length === 40 ? current.slice(0, 10) : current }] : []),
              ...branches.data.map((b) => ({ value: b.name, label: b.name })),
            ]}
          />
        )}
        <label className="plain-toggle">
          <input type="checkbox" checked={plain} onChange={(e) => setPlain(e.target.checked)} /> Plain code view
        </label>
      </div>
    </div>
  );
}

/** Navigates to the same page for another branch, keeping the other query values. */
export function useRevSwitch(slug: string, name: string, page: string, params: Record<string, string | undefined>) {
  const nav = useNavigate();
  return (branch: string) => nav(repoHref(slug, name, page, { ...params, rev: branch }));
}

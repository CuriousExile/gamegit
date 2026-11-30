import { useQuery } from '@tanstack/react-query';
import { Link, useNavigate } from 'react-router';
import { api } from '../api';
import { ownerHref, repoHref } from '../paths';
import { usePlainMode } from '../settings';
import { Select } from '../ui/Select';

export type RepoTab = 'code' | 'commits' | 'mrs' | 'leaderboard' | 'settings';

export { repoHref };

const TAB_NAMES: Record<RepoTab, string> = { code: 'Code', commits: 'Commits', mrs: 'Merge requests', leaderboard: 'Leaderboard', settings: 'Settings' };

/** Owner / name title, branch switcher and the plain-mode switch shared by repository pages
 *  (the page links live in the sidebar). */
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
  const repo = useQuery({ queryKey: ['repo', slug, name], queryFn: () => api.repo(slug, name) });
  return (
    <div className="repo-head">
      <h1 className="repo-title">
        <Link to={ownerHref(slug)}>{slug}</Link>
        <span className="repo-title-sep">/</span>
        <Link to={repoHref(slug, name, 'tree', { rev })} className="repo-title-name">
          {name}
        </Link>
        {repo.data && <span className={`vis-tag ${repo.data.visibility}`}>{repo.data.visibility}</span>}
        <span className="sr-only">{` — ${TAB_NAMES[tab]}`}</span>
      </h1>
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

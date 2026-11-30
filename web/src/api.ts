/** Typed client for /api/v1. Cookie session + CSRF header on every request. */

export interface User {
  id: number;
  username: string;
  display_name: string;
  email: string;
  is_admin: boolean;
  bio?: string;
  /** My own namespace's slug (from GET /me). */
  namespace?: string;
}
export type Role = 'owner' | 'maintainer' | 'developer' | 'reporter' | 'guest';
export interface Project {
  slug: string;
  name: string;
  description: string;
  role: Role;
  created_at: string;
  kind?: 'team' | 'user';
}
export type Visibility = 'private' | 'public';
export interface Repo {
  owner: string;
  owner_kind: 'team' | 'user';
  visibility: Visibility;
  description: string;
  name: string;
  default_branch: string;
  clone_url: string;
  created_at: string;
}
export interface RepoDetail extends Repo {
  refs: { name: string; oid: string }[];
}
export interface Token {
  id: number;
  name: string;
  created_at: string;
  last_used_at: string | null;
}

export interface Branch {
  name: string;
  oid: string;
  is_default: boolean;
}
export type EntryKind = 'blob' | 'tree' | 'submodule';
export interface TreeEntry {
  name: string;
  kind: EntryKind;
  mode: string;
  oid: string;
}
export interface Tree {
  rev_oid: string;
  path: string;
  entries: TreeEntry[];
}
export interface Blob {
  path: string;
  oid: string;
  size: number;
  binary: boolean;
  too_large: boolean;
  text?: string;
}
export interface CommitDto {
  oid: string;
  short: string;
  title: string;
  message: string;
  author_name: string;
  author_email: string;
  authored_at: string;
  committer_name: string;
  committed_at: string;
  parents: string[];
}
export type LineKind = 'context' | 'add' | 'del';
export interface DiffLine {
  kind: LineKind;
  old: number | null;
  new: number | null;
  text: string;
  no_newline?: boolean;
}
export interface Hunk {
  old_start: number;
  old_lines: number;
  new_start: number;
  new_lines: number;
  lines: DiffLine[];
}
export type FileStatus = 'added' | 'deleted' | 'modified' | 'renamed';
export interface FileDiff {
  path: string;
  old_path: string | null;
  status: FileStatus;
  old_oid: string | null;
  new_oid: string | null;
  old_mode: string | null;
  new_mode: string | null;
  binary: boolean;
  too_large: boolean;
  submodule: boolean;
  additions: number;
  deletions: number;
  hunks: Hunk[];
}
export interface DiffSet {
  files: FileDiff[];
  truncated: boolean;
}
export interface CommitDetail {
  commit: CommitDto;
  diff: DiffSet;
}
export interface Compare {
  base_oid: string;
  head_oid: string;
  merge_base: string | null;
  commits: CommitDto[];
  diff: DiffSet;
}

export interface UserRef {
  id: number;
  username: string;
  display_name: string;
}
export type MrState = 'open' | 'closed' | 'merged';
export type MergeMethod = 'merge' | 'squash' | 'ff';
export type Blocker =
  | { kind: 'not_open' }
  | { kind: 'source_missing' }
  | { kind: 'target_missing' }
  | { kind: 'approvals'; have: number; need: number }
  | { kind: 'conflicts' }
  | { kind: 'no_merge_base' }
  | { kind: 'method_unavailable'; method: string };
export interface Mergeability {
  can_merge: boolean;
  blockers: Blocker[];
  conflicts: string[];
}
export interface Approval {
  user: UserRef | null;
  head_oid: string;
  stale: boolean;
  created_at: string;
}
export interface MrSummary {
  number: number;
  title: string;
  author: UserRef | null;
  source_branch: string;
  target_branch: string;
  state: MrState;
  merge_method: string | null;
  created_at: string;
  updated_at: string;
}
export interface Mr extends MrSummary {
  quests?: QuestRef[];
  rewards?: Rewards | null;
  reverts?: number[];
  description: string;
  head_oid: string;
  base_oid: string | null;
  merged_by: UserRef | null;
  merged_at: string | null;
  merge_commit_oid: string | null;
  source_missing: boolean;
  mergeability: Mergeability;
  approvals: Approval[];
  can: { edit: boolean; approve: boolean; merge: boolean; comment: boolean };
}
export type ScoreKind = 'added' | 'behaviour_change' | 'refactor' | 'moved' | 'duplicate' | 'removed' | 'fallback' | 'ignored' | 'curve' | 'reach';
export interface ScoreReason {
  line: number | null;
  text: string;
  points_milli: number;
}
export interface ScoreItem {
  path: string;
  unit: string | null;
  kind: ScoreKind;
  points_milli: number;
  reasons: ScoreReason[];
}
export interface ScoreReport {
  scorer_version: number;
  total_milli: number;
  items: ScoreItem[];
}
export interface Score {
  status: 'pending' | 'ready' | 'failed' | 'too_large' | 'none';
  scorer_version: number | null;
  base_oid: string | null;
  head_oid: string | null;
  is_final: boolean;
  total_milli?: number;
  points?: number;
  report?: ScoreReport;
  error?: string;
}
export type Side = 'old' | 'new';
export interface Comment {
  id: number;
  author: UserRef | null;
  body: string;
  parent_id: number | null;
  path: string | null;
  side: Side | null;
  line: number | null;
  line_start: number | null;
  commit_oid: string | null;
  context: string | null;
  outdated: boolean;
  resolved: boolean;
  suggestion: { lines: string[]; applied_oid: string | null } | null;
  created_at: string;
  edited_at: string | null;
  deleted: boolean;
}
export interface NewComment {
  body: string;
  parent_id?: number;
  path?: string;
  side?: Side;
  line?: number;
  line_start?: number;
}
export interface ProjectSettings {
  required_approvals: number;
  merge_methods: MergeMethod[];
  reviewer_share_permille?: number;
}

export type LabelColor = 'ember' | 'moss' | 'sky' | 'gold' | 'rose' | 'violet' | 'slate' | 'sand';
export const LABEL_COLORS: LabelColor[] = ['ember', 'moss', 'sky', 'gold', 'rose', 'violet', 'slate', 'sand'];
export interface Label {
  id: number;
  name: string;
  color: LabelColor;
}
export interface Milestone {
  id: number;
  title: string;
  due_on: string | null;
  state: 'open' | 'closed';
}
export type IssueState = 'open' | 'closed';
export type Column = 'open' | 'claimed' | 'in_review' | 'done';
export interface IssueSummary {
  number: number;
  title: string;
  state: IssueState;
  author: UserRef | null;
  assignee: UserRef | null;
  labels: Label[];
  milestone: Milestone | null;
  bounty: number;
  column: Column;
  created_at: string;
  updated_at: string;
}
export interface LinkedMr {
  repo: string;
  number: number;
  title: string;
  state: string;
}
export interface IssueEvent {
  kind: string;
  actor: UserRef | null;
  data: Record<string, unknown>;
  at: string;
}
export interface Issue extends IssueSummary {
  description: string;
  reviewer_share_permille: number;
  closed_by_mr: LinkedMr | null;
  funders: { user: UserRef | null; amount: number }[];
  linked_mrs: LinkedMr[];
  events: IssueEvent[];
  can: { claim: boolean; unclaim: boolean; assign: boolean; fund: boolean; close: boolean; reopen: boolean; edit: boolean; comment: boolean };
}
export interface IssueComment {
  id: number;
  author: UserRef | null;
  body: string;
  created_at: string;
  edited_at: string | null;
  deleted: boolean;
}
export interface IssueFilter {
  state?: string;
  label?: string;
  milestone?: string;
  assignee?: string;
  q?: string;
}
export interface Member {
  user: UserRef;
  role: Role;
}
export interface QuestRef {
  number: number;
  title: string;
  state: IssueState;
  bounty: number;
  assignee: UserRef | null;
  eligible: boolean;
  reason: 'claimed_by_other' | 'closed' | 'funded_by_author' | null;
  resolved_here?: boolean;
}
export interface Rewards {
  xp: { user: UserRef | null; xp_milli: number }[];
  payouts: { issue_number: number; legs: { user: UserRef | null; gold: number }[] }[];
  reverted: { by_mr: number | null; commit: string | null } | null;
}
export type TxnKind = 'allowance' | 'bounty' | 'refund' | 'payout' | 'reversal' | 'purchase' | 'fulfil' | 'shop_refund';
export interface PurseEntry {
  txn_id: number;
  account: 'wallet' | 'budget';
  kind: TxnKind;
  amount: number;
  balance_after: number;
  memo: string;
  created_at: string;
  project: string | null;
  issue_number: number | null;
  repo: string | null;
  mr_number: number | null;
}
export interface Purse {
  wallet: number;
  budget: number | null;
  is_manager: boolean;
  direct_reports: number;
  monthly_income: number;
  cap: number;
  last_grant: { period: string; amount: number } | null;
  entries: PurseEntry[];
}

export interface Level {
  level: number;
  rank: string;
  floor: number;
  next: number | null;
}
export interface XpLine {
  kind: 'author' | 'review' | 'reversal';
  xp_milli: number;
  earned_at: string;
  project: string | null;
  repo: string | null;
  mr_number: number | null;
  mr_title: string | null;
}
export interface Profile {
  user: UserRef;
  level: Level;
  xp_milli: number;
  recent: XpLine[];
  manager: UserRef | null;
  reports: UserRef[];
  bio: string;
  avatar_version: number | null;
  repos: Repo[];
}
export interface Owner {
  kind: 'team' | 'user';
  slug: string;
  name: string;
  description: string;
  user: UserRef | null;
  role: Role | null;
  repos: Repo[];
}
export interface Contributions {
  from: string;
  to: string;
  total: number;
  days: { day: string; count: number }[];
  repos: { owner: string; name: string; visibility: Visibility; commits: number }[];
}
export interface SearchResult {
  users: UserRef[];
  owners: { slug: string; name: string }[];
  repos: Repo[];
  quests: { project: string; number: number; title: string; state: string }[];
  mrs: { owner: string; repo: string; number: number; title: string; state: string }[];
}
export interface BoardRow {
  rank: number;
  user: UserRef | null;
  xp_milli: number;
  level: Level;
}
export interface ShopItem {
  id: number;
  name: string;
  description: string;
  icon: string[];
  price: number;
  stock: number | null;
  per_user_limit: number | null;
  active: boolean;
}
export type ShopItemInput = Omit<ShopItem, 'id'>;
export interface PurchaseDto {
  id: number;
  item: { id: number; name: string; icon: string[] } | null;
  user: UserRef | null;
  price: number;
  state: 'pending' | 'fulfilled' | 'refunded';
  created_at: string;
  decided_at: string | null;
}

export interface GuildMember {
  id: number;
  username: string;
  display_name: string;
  manager_id: number | null;
}
export interface AdminUser {
  id: number;
  username: string;
  display_name: string;
  email: string;
  is_admin: boolean;
  manager: UserRef | null;
}

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly details?: { blockers?: Blocker[]; conflicts?: string[] },
  ) {
    super(message);
  }
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = { 'X-Gamegit-Csrf': '1' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  const res = await fetch(`/api/v1${path}`, {
    method,
    headers,
    credentials: 'same-origin',
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (res.status === 204) return undefined as T;
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new ApiError(res.status, data?.error?.code ?? 'error', data?.error?.message ?? res.statusText, data?.error?.details);
  return data as T;
}

const enc = encodeURIComponent;
const repoPath = (slug: string, name: string) => `/projects/${enc(slug)}/repos/${enc(name)}`;
/** Query string from defined, non-empty values. */
export function qs(params: Record<string, string | number | undefined | null>): string {
  const parts = Object.entries(params)
    .filter(([, v]) => v !== undefined && v !== null && v !== '')
    .map(([k, v]) => `${enc(k)}=${enc(String(v))}`);
  return parts.length ? `?${parts.join('&')}` : '';
}

export const api = {
  login: (username: string, password: string) => call<User>('POST', '/session', { username, password }),
  logout: () => call<void>('DELETE', '/session'),
  me: () => call<User>('GET', '/me'),
  projects: () => call<Project[]>('GET', '/projects'),
  project: (slug: string) => call<Project>('GET', `/projects/${encodeURIComponent(slug)}`),
  createProject: (p: { slug: string; name: string; description: string }) => call<Project>('POST', '/projects', p),
  repos: (slug: string) => call<Repo[]>('GET', `/projects/${encodeURIComponent(slug)}/repos`),
  repo: (slug: string, name: string) => call<RepoDetail>('GET', `/projects/${encodeURIComponent(slug)}/repos/${encodeURIComponent(name)}`),
  createRepo: (slug: string, name: string, opts: { visibility?: Visibility; description?: string } = {}) =>
    call<Repo>('POST', `/projects/${encodeURIComponent(slug)}/repos`, { name, ...opts }),
  updateRepo: (slug: string, name: string, body: { visibility?: Visibility; description?: string }) => call<Repo>('PATCH', repoPath(slug, name), body),
  allRepos: (scope?: 'member') => call<Repo[]>('GET', `/repos${qs({ scope })}`),
  owner: (name: string) => call<Owner>('GET', `/owners/${enc(name)}`),
  updateMe: (body: { display_name?: string; bio?: string }) => call<User>('PATCH', '/me', body),
  putAvatar: async (file: File) => {
    const res = await fetch('/api/v1/me/avatar', { method: 'PUT', headers: { 'X-Gamegit-Csrf': '1', 'Content-Type': file.type || 'application/octet-stream' }, credentials: 'same-origin', body: file });
    if (!res.ok) {
      const data = await res.json().catch(() => ({}));
      throw new ApiError(res.status, data?.error?.code ?? 'error', data?.error?.message ?? res.statusText);
    }
  },
  deleteAvatar: () => call<void>('DELETE', '/me/avatar'),
  avatars: () => call<{ username: string; version: number }[]>('GET', '/avatars'),
  avatarUrl: (username: string, version: number) => `/api/v1/users/${enc(username)}/avatar?v=${version}`,
  contributions: (username: string, to?: string) => call<Contributions>('GET', `/users/${enc(username)}/contributions${qs({ to })}`),
  search: (q: string) => call<SearchResult>('GET', `/search${qs({ q })}`),
  branches: (slug: string, name: string) => call<Branch[]>('GET', `${repoPath(slug, name)}/branches`),
  tree: (slug: string, name: string, rev?: string, path?: string) => call<Tree>('GET', `${repoPath(slug, name)}/tree${qs({ rev, path })}`),
  blob: (slug: string, name: string, rev: string | undefined, path: string) => call<Blob>('GET', `${repoPath(slug, name)}/blob${qs({ rev, path })}`),
  rawUrl: (slug: string, name: string, rev: string | undefined, path: string) => `/api/v1${repoPath(slug, name)}/raw${qs({ rev, path })}`,
  commits: (slug: string, name: string, rev?: string, path?: string, page = 0) =>
    call<{ commits: CommitDto[]; next_page?: number }>('GET', `${repoPath(slug, name)}/commits${qs({ rev, path, page: page || undefined })}`),
  commit: (slug: string, name: string, oid: string) => call<CommitDetail>('GET', `${repoPath(slug, name)}/commits/${enc(oid)}`),
  compare: (slug: string, name: string, base: string, head: string) => call<Compare>('GET', `${repoPath(slug, name)}/compare${qs({ base, head })}`),
  mrs: (slug: string, name: string, state = 'open', page = 0) => call<MrSummary[]>('GET', `${repoPath(slug, name)}/mrs${qs({ state, page: page || undefined })}`),
  mr: (slug: string, name: string, n: number) => call<Mr>('GET', `${repoPath(slug, name)}/mrs/${n}`),
  createMr: (slug: string, name: string, body: { title: string; description: string; source_branch: string; target_branch: string }) =>
    call<Mr>('POST', `${repoPath(slug, name)}/mrs`, body),
  updateMr: (slug: string, name: string, n: number, body: { title?: string; description?: string; state?: 'open' | 'closed' }) =>
    call<Mr>('PATCH', `${repoPath(slug, name)}/mrs/${n}`, body),
  mrDiff: (slug: string, name: string, n: number) => call<DiffSet>('GET', `${repoPath(slug, name)}/mrs/${n}/diff`),
  mrCommits: (slug: string, name: string, n: number) => call<CommitDto[]>('GET', `${repoPath(slug, name)}/mrs/${n}/commits`),
  mrScore: (slug: string, name: string, n: number) => call<Score>('GET', `${repoPath(slug, name)}/mrs/${n}/score`),
  comments: (slug: string, name: string, n: number) => call<Comment[]>('GET', `${repoPath(slug, name)}/mrs/${n}/comments`),
  addComment: (slug: string, name: string, n: number, c: NewComment) => call<Comment>('POST', `${repoPath(slug, name)}/mrs/${n}/comments`, c),
  editComment: (slug: string, name: string, n: number, id: number, body: string) => call<Comment>('PATCH', `${repoPath(slug, name)}/mrs/${n}/comments/${id}`, { body }),
  deleteComment: (slug: string, name: string, n: number, id: number) => call<void>('DELETE', `${repoPath(slug, name)}/mrs/${n}/comments/${id}`),
  resolve: (slug: string, name: string, n: number, id: number, resolved: boolean) =>
    call<Comment>('POST', `${repoPath(slug, name)}/mrs/${n}/comments/${id}/resolve`, { resolved }),
  applySuggestion: (slug: string, name: string, n: number, id: number, head_oid: string) =>
    call<Comment>('POST', `${repoPath(slug, name)}/mrs/${n}/comments/${id}/apply`, { head_oid }),
  approve: (slug: string, name: string, n: number, head_oid: string) => call<Mr>('POST', `${repoPath(slug, name)}/mrs/${n}/approve`, { head_oid }),
  unapprove: (slug: string, name: string, n: number) => call<Mr>('DELETE', `${repoPath(slug, name)}/mrs/${n}/approve`),
  merge: (slug: string, name: string, n: number, method: MergeMethod, message?: string) =>
    call<Mr & { final_points: number }>('POST', `${repoPath(slug, name)}/mrs/${n}/merge`, { method, message }),
  settings: (slug: string) => call<ProjectSettings>('GET', `/projects/${enc(slug)}/settings`),
  putSettings: (slug: string, s: ProjectSettings) => call<ProjectSettings>('PUT', `/projects/${enc(slug)}/settings`, s),
  issues: (slug: string, f: IssueFilter = {}, page = 0) => call<IssueSummary[]>('GET', `/projects/${enc(slug)}/issues${qs({ ...f, page: page || undefined })}`),
  issue: (slug: string, n: number) => call<Issue>('GET', `/projects/${enc(slug)}/issues/${n}`),
  createIssue: (slug: string, body: { title: string; description: string }) => call<Issue>('POST', `/projects/${enc(slug)}/issues`, body),
  updateIssue: (
    slug: string,
    n: number,
    body: { title?: string; description?: string; labels?: number[]; milestone?: number | null; assignee?: string | null; state?: IssueState },
  ) => call<Issue>('PATCH', `/projects/${enc(slug)}/issues/${n}`, body),
  claim: (slug: string, n: number) => call<Issue>('POST', `/projects/${enc(slug)}/issues/${n}/claim`, {}),
  unclaim: (slug: string, n: number) => call<Issue>('DELETE', `/projects/${enc(slug)}/issues/${n}/claim`),
  fund: (slug: string, n: number, amount: number) => call<Issue>('POST', `/projects/${enc(slug)}/issues/${n}/bounty`, { amount }),
  issueComments: (slug: string, n: number) => call<IssueComment[]>('GET', `/projects/${enc(slug)}/issues/${n}/comments`),
  addIssueComment: (slug: string, n: number, body: string) => call<IssueComment>('POST', `/projects/${enc(slug)}/issues/${n}/comments`, { body }),
  labels: (slug: string) => call<Label[]>('GET', `/projects/${enc(slug)}/labels`),
  createLabel: (slug: string, name: string, color: LabelColor) => call<Label>('POST', `/projects/${enc(slug)}/labels`, { name, color }),
  deleteLabel: (slug: string, id: number) => call<void>('DELETE', `/projects/${enc(slug)}/labels/${id}`),
  milestones: (slug: string) => call<Milestone[]>('GET', `/projects/${enc(slug)}/milestones`),
  createMilestone: (slug: string, title: string, due_on: string | null) => call<Milestone>('POST', `/projects/${enc(slug)}/milestones`, { title, due_on }),
  updateMilestone: (slug: string, m: Milestone) => call<Milestone>('PATCH', `/projects/${enc(slug)}/milestones/${m.id}`, m),
  members: (slug: string) => call<Member[]>('GET', `/projects/${enc(slug)}/members`),
  purse: (before?: number) => call<Purse>('GET', `/me/purse${qs({ before })}`),
  profile: (username: string) => call<Profile>('GET', `/users/${enc(username)}`),
  leaderboard: (slug: string, name: string, window: 'all' | '30d') => call<BoardRow[]>('GET', `${repoPath(slug, name)}/leaderboard${qs({ window })}`),
  shopItems: () => call<ShopItem[]>('GET', '/shop/items'),
  createItem: (it: ShopItemInput) => call<ShopItem>('POST', '/shop/items', it),
  updateItem: (id: number, it: Partial<ShopItemInput>) => call<ShopItem>('PATCH', `/shop/items/${id}`, it),
  buy: (id: number) => call<PurchaseDto>('POST', `/shop/items/${id}/buy`, {}),
  purchases: (all = false, state?: string) => call<PurchaseDto[]>('GET', `/shop/purchases${qs({ all: all ? 1 : undefined, state })}`),
  fulfil: (id: number) => call<PurchaseDto>('POST', `/shop/purchases/${id}/fulfil`, {}),
  refund: (id: number) => call<PurchaseDto>('POST', `/shop/purchases/${id}/refund`, {}),
  guilds: () => call<GuildMember[]>('GET', '/guilds'),
  adminUsers: () => call<AdminUser[]>('GET', '/admin/users'),
  setManager: (id: number, manager: string | null) => call<{ ok: boolean }>('PUT', `/admin/users/${id}/manager`, { manager }),
  createUser: (u: { username: string; display_name: string; email: string; password: string; is_admin: boolean }) => call<User>('POST', '/admin/users', u),
  tokens: () => call<Token[]>('GET', '/tokens'),
  createToken: (name: string) => call<{ id: number; name: string; token: string }>('POST', '/tokens', { name }),
  deleteToken: (id: number) => call<void>('DELETE', `/tokens/${id}`),
};

export const canManage = (r: Role) => r === 'owner' || r === 'maintainer';
export const canDevelop = (r: Role) => canManage(r) || r === 'developer';

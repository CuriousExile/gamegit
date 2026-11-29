/** Typed client for /api/v1. Cookie session + CSRF header on every request. */

export interface User {
  id: number;
  username: string;
  display_name: string;
  email: string;
  is_admin: boolean;
}
export type Role = 'owner' | 'maintainer' | 'developer' | 'reporter' | 'guest';
export interface Project {
  slug: string;
  name: string;
  description: string;
  role: Role;
  created_at: string;
}
export interface Repo {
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

export class ApiError extends Error {
  constructor(readonly status: number, readonly code: string, message: string) {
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
  if (!res.ok) throw new ApiError(res.status, data?.error?.code ?? 'error', data?.error?.message ?? res.statusText);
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
  createRepo: (slug: string, name: string) => call<Repo>('POST', `/projects/${encodeURIComponent(slug)}/repos`, { name }),
  branches: (slug: string, name: string) => call<Branch[]>('GET', `${repoPath(slug, name)}/branches`),
  tree: (slug: string, name: string, rev?: string, path?: string) => call<Tree>('GET', `${repoPath(slug, name)}/tree${qs({ rev, path })}`),
  blob: (slug: string, name: string, rev: string | undefined, path: string) => call<Blob>('GET', `${repoPath(slug, name)}/blob${qs({ rev, path })}`),
  rawUrl: (slug: string, name: string, rev: string | undefined, path: string) => `/api/v1${repoPath(slug, name)}/raw${qs({ rev, path })}`,
  commits: (slug: string, name: string, rev?: string, path?: string, page = 0) =>
    call<{ commits: CommitDto[]; next_page?: number }>('GET', `${repoPath(slug, name)}/commits${qs({ rev, path, page: page || undefined })}`),
  commit: (slug: string, name: string, oid: string) => call<CommitDetail>('GET', `${repoPath(slug, name)}/commits/${enc(oid)}`),
  compare: (slug: string, name: string, base: string, head: string) => call<Compare>('GET', `${repoPath(slug, name)}/compare${qs({ base, head })}`),
  tokens: () => call<Token[]>('GET', '/tokens'),
  createToken: (name: string) => call<{ id: number; name: string; token: string }>('POST', '/tokens', { name }),
  deleteToken: (id: number) => call<void>('DELETE', `/tokens/${id}`),
};

export const canManage = (r: Role) => r === 'owner' || r === 'maintainer';

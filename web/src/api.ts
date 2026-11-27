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
  tokens: () => call<Token[]>('GET', '/tokens'),
  createToken: (name: string) => call<{ id: number; name: string; token: string }>('POST', '/tokens', { name }),
  deleteToken: (id: number) => call<void>('DELETE', `/tokens/${id}`),
};

export const canManage = (r: Role) => r === 'owner' || r === 'maintainer';

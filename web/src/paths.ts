// Every in-app URL is built here. Owners (people and teams) share the first segment:
// /<owner>, /<owner>/<repo>/<page>, /<owner>/-/<team page>.
import { qs } from './api';

const enc = encodeURIComponent;

/** First segments the app uses itself (mirrors the server's reserved names). */
export const RESERVED = new Set([
  'api', 'assets', 'login', 'logout', 'admin', 'shop', 'purse', 'tokens', 'guilds', 'teams',
  'search', 'settings', 'new', 'u', 'p', 'explore', 'dashboard', 'quests', 'help',
]);

export const ownerHref = (owner: string) => `/${enc(owner)}`;

/** `/<owner>/<repo>/<page>?rev=…&path=…` with every value encoded. */
export function repoHref(owner: string, repo: string, page = '', params: Record<string, string | number | undefined> = {}) {
  return `/${enc(owner)}/${enc(repo)}${page ? `/${page}` : ''}${qs(params)}`;
}

export const mrHref = (owner: string, repo: string, n: number) => repoHref(owner, repo, `mrs/${n}`);
export const questHref = (owner: string, n?: number | string) => `/${enc(owner)}/-/quests${n === undefined ? '' : `/${n}`}`;
export const teamSettingsHref = (owner: string) => `/${enc(owner)}/-/settings`;
export const userHref = (username: string) => `/u/${enc(username)}`;
export const searchHref = (q: string) => `/search${qs({ q })}`;

/** Which owner / repository a pathname belongs to (for the sidebar). */
export function routeContext(pathname: string): { owner?: string; repo?: string } {
  const seg = pathname.split('/').filter(Boolean).map((s) => decodeURIComponent(s));
  if (seg.length === 0 || RESERVED.has(seg[0])) return {};
  if (seg.length === 1 || seg[1] === '-') return { owner: seg[0] };
  return { owner: seg[0], repo: seg[1] };
}

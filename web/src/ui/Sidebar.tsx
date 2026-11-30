import { useQuery } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { Link, NavLink, useLocation } from 'react-router';
import { api, canManage } from '../api';
import { ownerHref, questHref, repoHref, routeContext, teamSettingsHref } from '../paths';
import { Sprite } from './Sprite';
import type { SpriteName } from '../forge/sprites';

function Item({ to, label, icon, end }: { to: string; label: string; icon?: SpriteName; end?: boolean }) {
  return (
    <NavLink to={to} end={end} className={({ isActive }) => `side-link ${isActive ? 'active' : ''}`}>
      <span className="side-icon" aria-hidden>
        {icon && <Sprite name={icon} scale={2} />}
      </span>
      {label}
    </NavLink>
  );
}

function Section({ title, children, label }: { title?: ReactNode; children: ReactNode; label: string }) {
  return (
    <nav className="side-section" aria-label={label}>
      {title && <div className="side-title">{title}</div>}
      {children}
    </nav>
  );
}

/** Repository or owner pages: the links that used to sit in a second tab bar. */
function ContextNav({ owner, repo }: { owner: string; repo?: string }) {
  const o = useQuery({ queryKey: ['owner', owner], queryFn: () => api.owner(owner), retry: false });
  const role = o.data?.role ?? null;
  const member = role !== null && role !== 'guest';
  if (repo) {
    return (
      <Section
        label="Repository"
        title={
          <>
            <Link to={ownerHref(owner)}>{owner}</Link> / <Link to={repoHref(owner, repo, 'tree')}>{repo}</Link>
          </>
        }
      >
        <Item to={repoHref(owner, repo, 'tree')} label="Code" icon="scroll" />
        <Item to={repoHref(owner, repo, 'commits')} label="Commits" />
        <Item to={repoHref(owner, repo, 'mrs')} label="Merge requests" />
        <Item to={repoHref(owner, repo, 'leaderboard')} label="Leaderboard" />
        {member && <Item to={questHref(owner)} label="Quests" />}
        {role && canManage(role) && <Item to={repoHref(owner, repo, 'settings')} label="Repository settings" />}
      </Section>
    );
  }
  if (!o.data) return null;
  return (
    <Section label={o.data.kind === 'team' ? 'Team' : 'Owner'} title={o.data.name}>
      <Item to={ownerHref(owner)} label="Repositories" icon="scroll" end />
      {member && <Item to={questHref(owner)} label="Quests" />}
      {role && canManage(role) && <Item to={teamSettingsHref(owner)} label={o.data.kind === 'team' ? 'Team settings' : 'Settings'} />}
    </Section>
  );
}

/** Left navigation: main sections, the current repository or owner, and my repositories. */
export function Sidebar({ isAdmin }: { isAdmin: boolean }) {
  const { pathname } = useLocation();
  const ctx = routeContext(pathname);
  const mine = useQuery({ queryKey: ['repos', 'member'], queryFn: () => api.allRepos('member') });
  return (
    <aside className="sidebar">
      <Section label="Main">
        <Item to="/" label="Dashboard" icon="sword" end />
        <Item to="/teams" label="Teams" icon="door" />
        <Item to="/guilds" label="Guilds" icon="avatar" />
        <Item to="/shop" label="Shop" icon="coin" />
        <Item to="/purse" label="Purse" />
        <Item to="/tokens" label="Access tokens" />
        {isAdmin && <Item to="/admin" label="Admin" icon="eye" />}
      </Section>
      {ctx.owner && <ContextNav owner={ctx.owner} repo={ctx.repo} />}
      <Section
        label="Your repositories"
        title={
          <span className="side-title-row">
            Your repositories
            <Link to="/new" className="side-new" aria-label="New repository">
              + New
            </Link>
          </span>
        }
      >
        {mine.data?.slice(0, 10).map((r) => (
          <NavLink key={`${r.owner}/${r.name}`} to={repoHref(r.owner, r.name)} className="side-link side-repo">
            <span className="side-repo-name">
              <span className="side-owner">{r.owner}/</span>
              {r.name}
            </span>
            {r.visibility === 'private' && <span className="vis-tag">private</span>}
          </NavLink>
        ))}
        {mine.data?.length === 0 && <p className="side-empty">None yet.</p>}
        {mine.data && mine.data.length > 10 && (
          <Link to="/" className="side-more">
            All {mine.data.length} on your dashboard
          </Link>
        )}
      </Section>
    </aside>
  );
}

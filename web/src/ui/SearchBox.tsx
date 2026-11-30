import { useQuery } from '@tanstack/react-query';
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { useNavigate } from 'react-router';
import { api, type SearchResult } from '../api';
import { mrHref, ownerHref, questHref, repoHref, searchHref, userHref } from '../paths';
import { Avatar } from './Avatar';

export interface Hit {
  group: string;
  label: string;
  detail?: string;
  href: string;
  user?: string;
}

/** Search results flattened in display order, each with where it leads. */
export function hits(r: SearchResult | undefined): Hit[] {
  if (!r) return [];
  return [
    ...r.repos.map((x) => ({ group: 'Repositories', label: `${x.owner}/${x.name}`, detail: x.visibility === 'private' ? 'private' : x.description, href: repoHref(x.owner, x.name) })),
    ...r.users.map((x) => ({ group: 'People', label: x.display_name, detail: `@${x.username}`, href: userHref(x.username), user: x.username })),
    ...r.owners.map((x) => ({ group: 'Teams', label: x.name, detail: x.slug, href: ownerHref(x.slug) })),
    ...r.quests.map((x) => ({ group: 'Quests', label: x.title, detail: `${x.project} #${x.number} · ${x.state}`, href: questHref(x.project, x.number) })),
    ...r.mrs.map((x) => ({ group: 'Merge requests', label: x.title, detail: `${x.owner}/${x.repo} !${x.number} · ${x.state}`, href: mrHref(x.owner, x.repo, x.number) })),
  ];
}

function useDebounced(v: string, ms: number) {
  const [d, setD] = useState(v);
  useEffect(() => {
    const t = setTimeout(() => setD(v), ms);
    return () => clearTimeout(t);
  }, [v, ms]);
  return d;
}

/** The header search: type to see grouped results, arrows to move, Enter to open; "/" focuses it. */
export function SearchBox() {
  const id = useId();
  const nav = useNavigate();
  const input = useRef<HTMLInputElement>(null);
  const [text, setText] = useState('');
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const q = useDebounced(text.trim(), 200);
  const res = useQuery({ queryKey: ['search', q], queryFn: () => api.search(q), enabled: q.length > 0 });
  const list = useMemo(() => hits(res.data), [res.data]);

  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (e.key === '/' && !e.metaKey && !e.ctrlKey && !t.closest('input, textarea, select, [contenteditable="true"]')) {
        e.preventDefault();
        input.current?.focus();
      }
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);

  const go = (href: string) => {
    setOpen(false);
    setText('');
    input.current?.blur();
    nav(href);
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setOpen(true);
      setActive((a) => Math.min(list.length - 1, a + 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive((a) => Math.max(-1, a - 1));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (active >= 0 && list[active]) go(list[active].href);
      else if (text.trim()) go(searchHref(text.trim()));
    } else if (e.key === 'Escape') {
      setOpen(false);
      setActive(-1);
    }
  };
  const showList = open && q.length > 0 && text.trim().length > 0;
  let lastGroup = '';
  return (
    <div className="search" role="search">
      <input
        ref={input}
        type="search"
        role="combobox"
        aria-label="Search Gamegit"
        aria-expanded={showList}
        aria-controls={`${id}-results`}
        aria-activedescendant={showList && active >= 0 ? `${id}-hit-${active}` : undefined}
        aria-autocomplete="list"
        placeholder="Search repositories, people, quests…  ( / )"
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          setOpen(true);
          setActive(-1);
        }}
        onFocus={() => setOpen(true)}
        onBlur={() => setTimeout(() => setOpen(false), 150)}
        onKeyDown={onKey}
      />
      {showList && (
        <ul id={`${id}-results`} role="listbox" aria-label="Search results" className="search-results">
          {res.isLoading && <li className="search-note">Searching…</li>}
          {res.data && list.length === 0 && <li className="search-note">Nothing found for “{q}”.</li>}
          {list.map((h, i) => {
            const head = h.group !== lastGroup;
            lastGroup = h.group;
            return (
              <li key={`${h.group}:${h.href}`} role="presentation">
                {head && (
                  <div className="search-group" aria-hidden>
                    {h.group}
                  </div>
                )}
                <div
                  id={`${id}-hit-${i}`}
                  role="option"
                  aria-selected={i === active}
                  className={`search-hit ${i === active ? 'active' : ''}`}
                  onMouseDown={(e) => e.preventDefault()}
                  onMouseEnter={() => setActive(i)}
                  onClick={() => go(h.href)}
                >
                  {h.user && <Avatar username={h.user} size={18} />}
                  <span className="search-label">{h.label}</span>
                  {h.detail && <span className="search-detail">{h.detail}</span>}
                </div>
              </li>
            );
          })}
          {text.trim() && (
            <li role="presentation">
              <div className="search-hit search-all" role="option" aria-selected={false} onMouseDown={(e) => e.preventDefault()} onClick={() => go(searchHref(text.trim()))}>
                See all results for “{text.trim()}”
              </div>
            </li>
          )}
        </ul>
      )}
    </div>
  );
}

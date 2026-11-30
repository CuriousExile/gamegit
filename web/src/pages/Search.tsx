import { useQuery } from '@tanstack/react-query';
import { Link, useSearchParams } from 'react-router';
import { api } from '../api';
import { hits } from '../ui/SearchBox';
import { Avatar } from '../ui/Avatar';

export function SearchPage() {
  const [sp] = useSearchParams();
  const q = (sp.get('q') ?? '').trim();
  const res = useQuery({ queryKey: ['search', q], queryFn: () => api.search(q), enabled: q.length > 0 });
  const list = hits(res.data);
  const groups = [...new Set(list.map((h) => h.group))];
  return (
    <div className="page">
      <h1 className="page-title">Search{q && <> for “{q}”</>}</h1>
      {!q && <p className="muted">Type in the search box at the top.</p>}
      {res.isLoading && <p>Searching…</p>}
      {res.data && list.length === 0 && <p>Nothing found.</p>}
      {groups.map((g) => (
        <section key={g} aria-label={g}>
          <h2 className="section-head">{g}</h2>
          <ul className="hit-list">
            {list
              .filter((h) => h.group === g)
              .map((h) => (
                <li key={h.href}>
                  {h.user && <Avatar username={h.user} size={20} />}
                  <Link to={h.href}>{h.label}</Link>
                  {h.detail && <span className="muted"> {h.detail}</span>}
                </li>
              ))}
          </ul>
        </section>
      ))}
    </div>
  );
}

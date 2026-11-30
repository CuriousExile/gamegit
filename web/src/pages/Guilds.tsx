import { useQuery } from '@tanstack/react-query';
import { Link } from 'react-router';
import { api, type GuildMember } from '../api';

function Member({ u, children }: { u: GuildMember; children: Map<number, GuildMember[]> }) {
  const reports = children.get(u.id) ?? [];
  return (
    <li className={reports.length ? 'guild-master' : undefined}>
      <Link to={`/u/${encodeURIComponent(u.username)}`}>{u.display_name}</Link>
      {reports.length > 0 && <Guild master={u} members={reports} children={children} />}
    </li>
  );
}

function Guild({ master, members, children }: { master: GuildMember; members: GuildMember[]; children: Map<number, GuildMember[]> }) {
  return (
    <ul className="guild" aria-label={`Guild of ${master.display_name}`}>
      {members.map((m) => (
        <Member key={m.id} u={m} children={children} />
      ))}
    </ul>
  );
}

/** The org chart as guilds: every manager leads a guild of their direct reports (spec 6.4). */
export function GuildsPage() {
  const q = useQuery({ queryKey: ['guilds'], queryFn: api.guilds });
  if (q.error) return <p className="on-stone" role="alert">{(q.error as Error).message}</p>;
  const users = q.data ?? [];
  const ids = new Set(users.map((u) => u.id));
  const children = new Map<number, GuildMember[]>();
  for (const u of users)
    if (u.manager_id !== null && ids.has(u.manager_id)) children.set(u.manager_id, [...(children.get(u.manager_id) ?? []), u]);
  const roots = users.filter((u) => u.manager_id === null || !ids.has(u.manager_id));
  const masters = roots.filter((u) => children.has(u.id));
  const wanderers = roots.filter((u) => !children.has(u.id));
  return (
    <div className="repo-page game-page">
      <h1 className="mr-title">Guilds</h1>
      <p className="on-stone lead">Each manager leads a guild of their direct reports. Managers receive a monthly gold allowance for every member.</p>
      <div className="guild-banners">
        {masters.map((m) => (
          <section key={m.id} className="panel guild-banner" aria-label={`Guild master ${m.display_name}`}>
            <h2>
              <Link to={`/u/${encodeURIComponent(m.username)}`}>{m.display_name}</Link>
            </h2>
            <Guild master={m} members={children.get(m.id)!} children={children} />
          </section>
        ))}
      </div>
      {wanderers.length > 0 && (
        <section className="panel" aria-label="Without a guild">
          <h2>Wanderers</h2>
          <ul className="guild" aria-label="Wanderers">
            {wanderers.map((w) => (
              <li key={w.id}>
                <Link to={`/u/${encodeURIComponent(w.username)}`}>{w.display_name}</Link>
              </li>
            ))}
          </ul>
        </section>
      )}
      {q.data?.length === 0 && <p className="panel">Nobody here yet.</p>}
    </div>
  );
}

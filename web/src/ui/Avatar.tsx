import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { Link } from 'react-router';
import { api } from '../api';
import { userHref } from '../paths';

const HUES = ['#f3c75a', '#7cc8ff', '#a8dba0', '#e69bff', '#ffb070', '#8fd8e0', '#ff9f93', '#d6c39a'];

function hash(s: string): number {
  let h = 2166136261;
  for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
  return h >>> 0;
}

/** A 5×5 mirrored pixel pattern seeded by the username: the default avatar. */
export function PixelAvatar({ seed, size }: { seed: string; size: number }) {
  const h = hash(seed.toLowerCase());
  const color = HUES[h % HUES.length];
  const cells: [number, number][] = [];
  for (let y = 0; y < 5; y++) {
    for (let x = 0; x < 3; x++) {
      if ((h >>> (y * 3 + x + 3)) & 1) {
        cells.push([x, y]);
        if (x < 2) cells.push([4 - x, y]);
      }
    }
  }
  return (
    <svg className="avatar" width={size} height={size} viewBox="-1 -1 7 7" shapeRendering="crispEdges" aria-hidden>
      <rect x="-1" y="-1" width="7" height="7" fill="#241910" />
      {cells.map(([x, y]) => (
        <rect key={`${x},${y}`} x={x} y={y} width="1" height="1" fill={color} />
      ))}
    </svg>
  );
}

/** Usernames with an uploaded picture, and its version (one cached request for every list). */
export function useAvatarVersions() {
  return useQuery({ queryKey: ['avatars'], queryFn: api.avatars, staleTime: 60_000 });
}

/** A person's picture: their upload, or the pixel pattern. Decorative; the name sits beside it. */
export function Avatar({ username, size = 24 }: { username: string; size?: number }) {
  const versions = useAvatarVersions();
  const [broken, setBroken] = useState(false);
  const v = versions.data?.find((a) => a.username.toLowerCase() === username.toLowerCase())?.version;
  if (v === undefined || broken) return <PixelAvatar seed={username} size={size} />;
  return <img className="avatar" src={api.avatarUrl(username, v)} width={size} height={size} alt="" onError={() => setBroken(true)} />;
}

/** A person's name with their picture, linking to their profile. */
export function UserLink({ user, size = 20, className }: { user: { username: string; display_name: string } | null | undefined; size?: number; className?: string }) {
  if (!user) return <span className="user-link muted">someone</span>;
  return (
    <Link to={userHref(user.username)} className={`user-link ${className ?? ''}`} title={`@${user.username}`} aria-label={`${user.display_name} (@${user.username})`}>
      <Avatar username={user.username} size={size} />
      <span>{user.display_name}</span>
    </Link>
  );
}

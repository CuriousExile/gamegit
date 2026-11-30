import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-router';
import type { User } from '../api';
import { userHref } from '../paths';
import { Avatar } from './Avatar';

/** The avatar button at the top right: profile, settings, leave. */
export function UserMenu({ me, onLeave }: { me: User; onLeave: () => void }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    document.addEventListener('mousedown', close);
    document.addEventListener('keydown', esc);
    return () => {
      document.removeEventListener('mousedown', close);
      document.removeEventListener('keydown', esc);
    };
  }, [open]);
  return (
    <div className="user-menu" ref={box}>
      <button type="button" className="user-menu-btn" aria-haspopup="menu" aria-expanded={open} aria-label={`Account menu for ${me.display_name}`} onClick={() => setOpen(!open)}>
        <Avatar username={me.username} size={34} />
      </button>
      {open && (
        <div className="user-menu-pop" role="menu">
          <div className="user-menu-who">
            Signed in as <strong>{me.display_name}</strong>
            <div className="muted">@{me.username}</div>
          </div>
          <Link role="menuitem" to={userHref(me.username)} onClick={() => setOpen(false)}>
            Your profile
          </Link>
          <Link role="menuitem" to="/new" onClick={() => setOpen(false)}>
            New repository
          </Link>
          <Link role="menuitem" to="/settings" onClick={() => setOpen(false)}>
            Settings
          </Link>
          <button role="menuitem" type="button" onClick={onLeave}>
            Leave
          </button>
        </div>
      )}
    </div>
  );
}

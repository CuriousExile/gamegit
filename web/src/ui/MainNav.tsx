import { Link } from 'react-router';
import { Plaque } from './Plaque';

/** The plaques on the top beam; administration only for site admins. */
export function MainNav({ isAdmin }: { isAdmin: boolean }) {
  return (
    <nav className="beam-nav" aria-label="Main">
      <Plaque to="/" label="Projects" end />
      <Plaque to="/guilds" label="Guilds" />
      <Plaque to="/shop" label="Shop" />
      <Plaque to="/purse" label="Purse" />
      <Plaque to="/tokens" label="Tokens" />
      {isAdmin && <Plaque to="/admin" label="Admin" />}
    </nav>
  );
}

/** Tabs between the administration pages. */
export function AdminTabs({ current }: { current: 'users' | 'shop' }) {
  return (
    <nav className="repo-tabs" aria-label="Administration">
      {(
        [
          ['users', 'Users', '/admin/users'],
          ['shop', 'Shop', '/admin/shop'],
        ] as const
      ).map(([k, label, to]) => (
        <Link key={k} to={to} className={`repo-tab ${current === k ? 'active' : ''}`} aria-current={current === k ? 'page' : undefined}>
          {label}
        </Link>
      ))}
    </nav>
  );
}

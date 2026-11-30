import { Link } from 'react-router';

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

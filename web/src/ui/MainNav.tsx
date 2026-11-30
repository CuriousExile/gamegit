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
      {isAdmin && <Plaque to="/admin/users" label="Users" />}
      {isAdmin && <Plaque to="/admin/shop" label="Shop admin" />}
    </nav>
  );
}

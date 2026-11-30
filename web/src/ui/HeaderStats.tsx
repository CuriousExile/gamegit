import { useQuery } from '@tanstack/react-query';
import { Link } from 'react-router';
import { api } from '../api';
import { Gold } from './Gold';
import { levelText } from './LevelBadge';

/** Level and gold next to the user's name in the header. */
export function HeaderStats({ username }: { username: string }) {
  const profile = useQuery({ queryKey: ['profile', username], queryFn: () => api.profile(username) });
  const purse = useQuery({ queryKey: ['purse'], queryFn: () => api.purse() });
  return (
    <span className="header-stats">
      {profile.data && (
        <Link to={`/u/${encodeURIComponent(username)}`} className="level-badge">
          {levelText(profile.data.level)}
        </Link>
      )}
      {purse.data && (
        <Link to="/purse" className="header-gold">
          <Gold amount={purse.data.wallet} />
        </Link>
      )}
    </span>
  );
}

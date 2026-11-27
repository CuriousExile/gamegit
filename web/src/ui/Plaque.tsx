import { useRef } from 'react';
import { NavLink } from 'react-router';
import { useTexture } from './useTexture';

function PlaqueInner({ active, label }: { active: boolean; label: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  useTexture(ref, active ? 'brass' : 'woodbtn', `plaque:${label}`);
  return (
    <span ref={ref} className={`tex plaque ${active ? 'active' : ''}`}>
      {label}
    </span>
  );
}

/** Navigation plaque on the top beam; brass when active. */
export function Plaque({ to, label, end }: { to: string; label: string; end?: boolean }) {
  return (
    <NavLink to={to} end={end} className="plaque-link">
      {({ isActive }) => <PlaqueInner active={isActive} label={label} />}
    </NavLink>
  );
}

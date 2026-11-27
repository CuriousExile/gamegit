import { useId, useState, type ReactNode } from 'react';
import { Textured } from './Textured';

/** Hover/focus tooltip shaped as a wooden sign hanging on two chains. */
export function Tooltip({ text, children }: { text: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <span
      className="tip-host"
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => setOpen(false)}
      onFocus={() => setOpen(true)}
      onBlur={() => setOpen(false)}
      aria-describedby={open ? id : undefined}
    >
      {children}
      {open && (
        <span className="tip" role="tooltip" id={id}>
          <span className="tip-chains" aria-hidden />
          <Textured as="span" kind="woodbtn" seedKey={`tip:${text}`} className="tip-sign">
            {text}
          </Textured>
        </span>
      )}
    </span>
  );
}

import type { ReactNode } from 'react';
import { Sprite } from './Sprite';
import { Textured } from './Textured';

interface Props {
  seedKey: string;
  torn?: boolean;
  pinned?: boolean;
  className?: string;
  children?: ReactNode;
}

/** A parchment notice, optionally torn and pinned. Text inside uses dark ink for contrast. */
export function Notice({ seedKey, torn = true, pinned = true, className, children }: Props) {
  return (
    <Textured kind="parchment" seedKey={seedKey} opts={{ torn }} className={`notice ${className ?? ''}`}>
      {pinned && <Sprite name="pin" className="notice-pin" />}
      {children}
    </Textured>
  );
}

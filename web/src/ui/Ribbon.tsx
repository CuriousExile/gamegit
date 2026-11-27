import type { ReactNode } from 'react';
import { Textured } from './Textured';

interface Props {
  color?: 'red' | 'green' | 'blue';
  banner?: boolean;
  seedKey: string;
  className?: string;
  children?: ReactNode;
}

/** Cloth ribbon (swallowtail right) or banner (both ends). */
export function Ribbon({ color = 'red', banner = false, seedKey, className, children }: Props) {
  return (
    <Textured kind="cloth" seedKey={seedKey} opts={{ color, both: banner }} className={`ribbon ${banner ? 'banner' : ''} ${className ?? ''}`}>
      {children}
    </Textured>
  );
}

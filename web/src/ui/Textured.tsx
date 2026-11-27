import { useRef, type CSSProperties, type ElementType, type ReactNode } from 'react';
import type { TexKind, TexOpts } from '../forge';
import { useTexture } from './useTexture';

interface Props {
  kind: TexKind;
  seedKey: string;
  opts?: TexOpts;
  as?: ElementType;
  className?: string;
  style?: CSSProperties;
  children?: ReactNode;
}

/** Any element with a procedural background. */
export function Textured({ kind, seedKey, opts, as: Tag = 'div', className, style, children }: Props) {
  const ref = useRef<HTMLElement>(null);
  useTexture(ref, kind, seedKey, opts);
  return (
    <Tag ref={ref} className={`tex ${className ?? ''}`} style={style}>
      {children}
    </Tag>
  );
}

import { useLayoutEffect, useRef, type CSSProperties, type ReactNode } from 'react';
import { ART_PX, drawInto, fitting, seedFrom } from '../forge';
import { useTexture } from './useTexture';

interface Props {
  kind?: 'wood' | 'iron';
  seedKey: string;
  fittings?: boolean;
  className?: string;
  style?: CSSProperties;
  children?: ReactNode;
}

function Fitting({ seed, fx, fy }: { seed: number; fx: boolean; fy: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    if (ref.current) drawInto(ref.current, fitting(seed, fx, fy));
  }, [seed, fx, fy]);
  const style: CSSProperties = { [fx ? 'right' : 'left']: -2 * ART_PX, [fy ? 'bottom' : 'top']: -2 * ART_PX };
  return <canvas ref={ref} className="fitting" style={style} aria-hidden />;
}

/** A wooden (mitred boards) or riveted iron frame around content, with optional iron corner fittings. */
export function Frame({ kind = 'wood', seedKey, fittings = kind === 'wood', className, style, children }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const t = kind === 'wood' ? 9 : 5;
  useTexture(ref, kind === 'wood' ? 'woodframe' : 'ironframe', seedKey, { t });
  const seed = seedFrom(seedKey);
  return (
    <div ref={ref} className={`tex frame frame-${kind} ${className ?? ''}`} style={{ padding: t * ART_PX, ...style }}>
      {children}
      {fittings &&
        [0, 1, 2, 3].map((i) => <Fitting key={i} seed={seed * 7 + i} fx={!!(i & 1)} fy={!!(i & 2)} />)}
    </div>
  );
}

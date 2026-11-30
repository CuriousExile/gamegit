import { useLayoutEffect, useRef } from 'react';
import { drawInto, iconPx } from '../forge';

/** A shop item's 12 × 12 pixel icon (R16). */
export function PixelIcon({ rows, scale = 4, label }: { rows: string[]; scale?: number; label?: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const key = rows.join('/');
  useLayoutEffect(() => {
    const c = ref.current;
    if (!c) return;
    const px = iconPx(key.split('/'));
    drawInto(c, px);
    c.style.width = `${px.w * scale}px`;
    c.style.height = `${px.h * scale}px`;
  }, [key, scale]);
  return <canvas ref={ref} className="sprite pixel-icon" role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true} />;
}

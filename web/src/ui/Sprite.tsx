import { useLayoutEffect, useRef } from 'react';
import { drawInto, sprite, type SpriteName } from '../forge';

interface Props {
  name: SpriteName;
  scale?: number;
  flip?: boolean;
  className?: string;
  label?: string;
}

/** Pixel-art icon with a dark outline. Decorative unless `label` is given. */
export function Sprite({ name, scale = 3, flip, className, label }: Props) {
  const ref = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    const c = ref.current;
    if (!c) return;
    const px = sprite(name, flip);
    drawInto(c, px);
    c.style.width = `${px.w * scale}px`;
    c.style.height = `${px.h * scale}px`;
  }, [name, scale, flip]);
  return <canvas ref={ref} className={`sprite ${className ?? ''}`} role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true} />;
}

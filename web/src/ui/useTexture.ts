import { useLayoutEffect, type RefObject } from 'react';
import { ART_PX, generate, seedFrom, toDataUrl, type TexKind, type TexOpts } from '../forge';

const cache = new Map<string, string | null>();
const MAX_CACHE = 400;

function textureUrl(kind: TexKind, w: number, h: number, seed: number, opts: TexOpts): string | null {
  const key = `${kind}|${w}|${h}|${seed}|${JSON.stringify(opts)}`;
  let url = cache.get(key);
  if (url === undefined) {
    url = toDataUrl(generate(kind, w, h, seed, opts));
    if (cache.size >= MAX_CACHE) cache.delete(cache.keys().next().value as string);
    cache.set(key, url);
  }
  return url;
}

/**
 * Paints a procedural texture as the element's background, sized to the element in art pixels.
 * The same `seedKey` always yields the same texture; resizes regenerate (debounced).
 */
export function useTexture(ref: RefObject<HTMLElement | null>, kind: TexKind, seedKey: string, opts: TexOpts = {}): void {
  const optsKey = JSON.stringify(opts);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const seed = seedFrom(seedKey);
    const parsed = JSON.parse(optsKey) as TexOpts;
    let last = '';
    const apply = () => {
      const r = el.getBoundingClientRect();
      const w = Math.max(4, Math.round(r.width / ART_PX));
      const h = Math.max(4, Math.round(r.height / ART_PX));
      const sig = `${w}x${h}`;
      if (sig === last) return;
      last = sig;
      const url = textureUrl(kind, w, h, seed, parsed);
      if (!url) return;
      el.style.backgroundImage = `url(${url})`;
      el.style.backgroundSize = `${w * ART_PX}px ${h * ART_PX}px`;
    };
    apply();
    if (typeof ResizeObserver === 'undefined') return;
    let t: ReturnType<typeof setTimeout> | undefined;
    const ro = new ResizeObserver(() => {
      clearTimeout(t);
      t = setTimeout(apply, 100);
    });
    ro.observe(el);
    return () => {
      clearTimeout(t);
      ro.disconnect();
    };
  }, [ref, kind, seedKey, optsKey]);
}

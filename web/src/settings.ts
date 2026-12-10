/** Per-browser preferences in localStorage, observable from any component. */
import { useCallback, useSyncExternalStore } from 'react';

const listeners = new Set<() => void>();

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function setPref(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* storage disabled: the preference lasts for this page only */
  }
  listeners.forEach((l) => l());
}

function subscribe(l: () => void) {
  listeners.add(l);
  window.addEventListener('storage', l);
  return () => {
    listeners.delete(l);
    window.removeEventListener('storage', l);
  };
}

export function usePref<T extends string>(key: string, fallback: T): [T, (v: T) => void] {
  const value = useSyncExternalStore(subscribe, () => read(key)) as T | null;
  const set = useCallback((v: T) => setPref(key, v), [key]);
  return [value ?? fallback, set];
}

/** Plain mode: code surfaces without textures or frames (docs/design.md, UI). */
export function usePlainMode(): [boolean, (v: boolean) => void] {
  const [v, set] = usePref<'0' | '1'>('gg.plainMode', '0');
  return [v === '1', useCallback((on: boolean) => set(on ? '1' : '0'), [set])];
}

export type DiffMode = 'unified' | 'split';
export const useDiffMode = () => usePref<DiffMode>('gg.diffMode', 'unified');

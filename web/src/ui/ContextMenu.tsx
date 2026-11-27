import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { SpriteName } from '../forge';
import { Sprite } from './Sprite';
import { Textured } from './Textured';

export interface MenuItem {
  label: string;
  icon?: SpriteName;
  shortcut?: string;
  onSelect: () => void;
}

/**
 * Wraps content with a themed right-click menu (an unrolled scroll).
 * Shift+right-click keeps the browser's native menu. Esc closes; arrow keys move.
 */
export function ContextMenu({ items, children }: { items: MenuItem[]; children: ReactNode }) {
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!pos) return;
    menuRef.current?.querySelector<HTMLButtonElement>('[role=menuitem]')?.focus();
    const close = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node)) setPos(null);
    };
    window.addEventListener('mousedown', close);
    return () => window.removeEventListener('mousedown', close);
  }, [pos]);

  const onKeyDown = (e: React.KeyboardEvent) => {
    const els = Array.from(menuRef.current?.querySelectorAll<HTMLButtonElement>('[role=menuitem]') ?? []);
    const i = els.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'Escape') {
      e.preventDefault();
      setPos(null);
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      els[(i + 1) % els.length]?.focus();
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      els[(i - 1 + els.length) % els.length]?.focus();
    }
  };

  return (
    <div
      className="ctx-host"
      onContextMenu={(e) => {
        if (e.shiftKey) return;
        e.preventDefault();
        setPos({ x: e.clientX, y: e.clientY });
      }}
    >
      {children}
      {pos && (
        <div ref={menuRef} role="menu" className="ctx-menu" style={{ left: pos.x, top: pos.y }} onKeyDown={onKeyDown}>
          <Textured kind="rod" seedKey="ctx:rod:top" className="rod" />
          <Textured kind="parchment" seedKey="ctx:sheet" className="ctx-sheet">
            {items.map((it) => (
              <button
                key={it.label}
                role="menuitem"
                type="button"
                className="ctx-item"
                onClick={() => {
                  setPos(null);
                  it.onSelect();
                }}
              >
                {it.icon && <Sprite name={it.icon} scale={2} />}
                <span>{it.label}</span>
                {it.shortcut && <kbd>{it.shortcut}</kbd>}
              </button>
            ))}
          </Textured>
          <Textured kind="rod" seedKey="ctx:rod:bottom" className="rod" />
        </div>
      )}
    </div>
  );
}

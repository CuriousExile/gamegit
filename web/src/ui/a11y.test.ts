import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

describe('contrast rules', () => {
  it('context_menu_items_never_turn_red_on_parchment', () => {
    const css = readFileSync(resolve(process.cwd(), 'src/ui/theme.css'), 'utf8');
    const rules = [...css.matchAll(/([^{}]*\.ctx-item[^{}]*)\{([^}]*)\}/g)];
    expect(rules.length).toBeGreaterThan(0);
    for (const [, , body] of rules) {
      const color = /(?:^|;)\s*color:\s*([^;]+)/.exec(body)?.[1]?.trim();
      if (color) expect(['var(--ink)', 'var(--ink-muted)'], body).toContain(color);
    }
  });

  it('label_chip_contrast', () => {
    const css = readFileSync(resolve(process.cwd(), 'src/ui/theme.css'), 'utf8');
    const v = (name: string) => new RegExp(`--${name}:\\s*(#[0-9a-f]{6})`, 'i').exec(css)?.[1];
    const lum = (hex: string) => {
      const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4));
      return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    };
    for (const c of ['ember', 'moss', 'sky', 'gold', 'rose', 'violet', 'slate', 'sand']) {
      const bg = v(`label-${c}-bg`);
      const fg = v(`label-${c}-fg`);
      expect(bg && fg, c).toBeTruthy();
      const [a, b] = [lum(bg!), lum(fg!)].sort((x, y) => y - x);
      expect((a + 0.05) / (b + 0.05), c).toBeGreaterThanOrEqual(4.5);
    }
  });
});

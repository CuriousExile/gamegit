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
});

import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { act, render, screen, within } from '@testing-library/react';

/** Exact text, whitespace kept (code lines start with indentation). */
const exact = (t: string) => screen.getByText(t, { normalizer: (x) => x });
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { FileDiff } from '../api';
import { setPref } from '../settings';
import { CodeSurface } from './CodeView';
import { DiffView } from './DiffView';

const file = (over: Partial<FileDiff> = {}): FileDiff => ({
  path: 'src/lib.rs',
  old_path: null,
  status: 'modified',
  old_oid: 'a',
  new_oid: 'b',
  old_mode: '100644',
  new_mode: '100644',
  binary: false,
  too_large: false,
  submodule: false,
  additions: 1,
  deletions: 1,
  hunks: [
    {
      old_start: 1,
      old_lines: 3,
      new_start: 1,
      new_lines: 3,
      lines: [
        { kind: 'context', old: 1, new: 1, text: 'fn a() {' },
        { kind: 'del', old: 2, new: null, text: '    1' },
        { kind: 'add', old: null, new: 2, text: '    2' },
        { kind: 'context', old: 3, new: 3, text: '}' },
      ],
    },
  ],
  ...over,
});

describe('diff view', () => {
  afterEach(() => localStorage.clear());

  it('diff_unified_renders_add_and_del_rows_with_numbers', () => {
    render(<DiffView files={[file()]} mode="unified" />);
    const del = exact('    1').closest('[data-kind]')!;
    const add = exact('    2').closest('[data-kind]')!;
    expect(del).toHaveAttribute('data-kind', 'del');
    expect(add).toHaveAttribute('data-kind', 'add');
    expect(within(del as HTMLElement).getByText('2', { selector: '.ln-old' })).toBeInTheDocument();
    expect(within(add as HTMLElement).getByText('2', { selector: '.ln-new' })).toBeInTheDocument();
    expect(screen.getByText('@@ -1,3 +1,3 @@')).toBeInTheDocument();
    expect(screen.getByText('+1')).toBeInTheDocument();
    expect(screen.getByText('−1')).toBeInTheDocument();
  });

  it('diff_split_puts_old_left_new_right', () => {
    render(<DiffView files={[file()]} mode="split" />);
    const row = exact('    1').closest('.split-row')!;
    const cells = row.querySelectorAll('.split-text');
    expect(cells[0]).toHaveTextContent('1');
    expect(cells[1]).toHaveTextContent('2');
    expect(cells[0].closest('[data-kind]')).toHaveAttribute('data-kind', 'del');
    expect(cells[1].closest('[data-kind]')).toHaveAttribute('data-kind', 'add');
  });

  it('binary_and_too_large_show_placeholders', () => {
    render(
      <DiffView
        files={[file({ path: 'a.bin', binary: true, hunks: [] }), file({ path: 'big.txt', too_large: true, hunks: [] })]}
        mode="unified"
        rawHref={(f) => `/raw/${f.path}`}
      />,
    );
    expect(screen.getByText(/binary file/i)).toBeInTheDocument();
    expect(screen.getByText(/too large to display/i)).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: /download/i })[0]).toHaveAttribute('href', '/raw/a.bin');
  });

  it('line_action_button_is_keyboard_reachable', async () => {
    const user = userEvent.setup();
    const onLineAction = vi.fn();
    render(<DiffView files={[file()]} mode="unified" onLineAction={onLineAction} />);
    const btn = screen.getByRole('button', { name: 'Comment on new line 2' });
    btn.focus();
    await user.keyboard('{Enter}');
    expect(onLineAction).toHaveBeenCalledWith(expect.objectContaining({ path: 'src/lib.rs' }), 2, 'new', undefined);
    await user.click(screen.getByRole('button', { name: 'Comment on old line 2' }));
    expect(onLineAction).toHaveBeenLastCalledWith(expect.anything(), 2, 'old', undefined);
    // Shift+click a second new-side line makes a range.
    await user.click(screen.getByRole('button', { name: 'Comment on new line 1' }));
    await user.keyboard('{Shift>}');
    await user.click(screen.getByRole('button', { name: 'Comment on new line 3' }));
    await user.keyboard('{/Shift}');
    expect(onLineAction).toHaveBeenLastCalledWith(expect.anything(), 3, 'new', 1);
  });

  it('collapse_hides_file_body', async () => {
    render(<DiffView files={[file()]} mode="unified" />);
    const toggle = screen.getByRole('button', { name: /collapse src\/lib.rs/i });
    await userEvent.click(toggle);
    expect(screen.queryByText('    2', { normalizer: (x) => x })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /expand src\/lib.rs/i })).toHaveAttribute('aria-expanded', 'false');
  });

  it('plain_mode_removes_textured_frame_from_code', () => {
    const { container } = render(<CodeSurface seedKey="x">code</CodeSurface>);
    expect(container.querySelector('.frame')).not.toBeNull();
    act(() => setPref('gg.plainMode', '1'));
    expect(container.querySelector('.frame')).toBeNull();
    expect(container.querySelector('.code-surface-plain')).not.toBeNull();
    expect(screen.getByText('code')).toBeInTheDocument();
  });

  it('a11y_contrast_of_diff_colors', () => {
    const css = readFileSync(resolve(process.cwd(), 'src/ui/theme.css'), 'utf8');
    const v = (name: string) => {
      const m = new RegExp(`${name}:\\s*(#[0-9a-fA-F]{6})`).exec(css);
      expect(m, name).not.toBeNull();
      return m![1];
    };
    const lum = (hex: string) => {
      const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
      const l = c.map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4));
      return 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2];
    };
    const ratio = (a: string, b: string) => {
      const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
      return (x + 0.05) / (y + 0.05);
    };
    const fg = v('--code-fg');
    for (const bg of ['--code-bg', '--diff-add-bg', '--diff-del-bg', '--diff-hunk-bg']) {
      expect(ratio(fg, v(bg)), bg).toBeGreaterThanOrEqual(7);
    }
  });
});

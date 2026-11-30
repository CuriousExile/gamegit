import { describe, expect, it } from 'vitest';
import { highlightLines, languageFor } from './highlight';

describe('languageFor', () => {
  it('maps extensions and names', () => {
    expect(languageFor('src/main.rs')).toBe('rust');
    expect(languageFor('web/App.tsx')).toBe('typescript');
    expect(languageFor('a/b.py')).toBe('python');
    expect(languageFor('Cargo.toml')).toBe('ini');
    expect(languageFor('Dockerfile')).toBe('dockerfile');
    expect(languageFor('notes.unknownext')).toBeNull();
    expect(languageFor('LICENSE')).toBeNull();
  });
});

describe('highlightLines', () => {
  it('marks rust keywords', () => {
    const [l] = highlightLines('fn main() {}', 'rust');
    expect(l).toContain('<span class="hljs-keyword">fn</span>');
  });

  it('keeps one entry per line and reopens spans across lines', () => {
    const src = 'let a = 1;\n/* one\ntwo\nthree */\nlet b = 2;';
    const lines = highlightLines(src, 'rust');
    expect(lines).toHaveLength(5);
    for (const i of [1, 2, 3]) {
      expect(lines[i].startsWith('<span class="hljs-comment">')).toBe(true);
      expect(lines[i].endsWith('</span>')).toBe(true);
    }
    expect(lines[2]).toBe('<span class="hljs-comment">two</span>');
    expect(lines[4]).not.toContain('hljs-comment');
  });

  it('escapes markup from file contents', () => {
    const lines = highlightLines('<script>alert(1)</script>', null);
    expect(lines[0]).toBe('&lt;script&gt;alert(1)&lt;/script&gt;');
    const ts = highlightLines('const s = "<img src=x onerror=1>";', 'typescript');
    expect(ts[0]).not.toContain('<img');
  });

  it('falls back to plain text for unknown languages', () => {
    expect(highlightLines('a & b\nc', 'no-such-lang')).toEqual(['a &amp; b', 'c']);
  });
});

describe('CodeView', () => {
  it('renders highlighted lines once the highlighter loads', async () => {
    const { render, waitFor } = await import('@testing-library/react');
    const { CodeView } = await import('./CodeView');
    const { createElement } = await import('react');
    const { container } = render(createElement(CodeView, { text: 'fn main() {}\n// done\n', path: 'src/main.rs' }));
    await waitFor(() => expect(container.querySelector('.hljs-keyword')?.textContent).toBe('fn'));
    expect(container.querySelectorAll('.cv-row')).toHaveLength(2);
    expect(container.querySelector('#L2 .hljs-comment')?.textContent).toBe('// done');
  });
});

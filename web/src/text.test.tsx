import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { parseSuggestion, renderText } from './text';

describe('safe markup', () => {
  it('render_text_never_injects_html', () => {
    const { container } = render(<div>{renderText('<img src=x onerror="alert(1)"> and <b>bold</b>')}</div>);
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('b')).toBeNull();
    expect(screen.getByText(/<img src=x onerror="alert\(1\)"> and <b>bold<\/b>/)).toBeInTheDocument();
  });

  it('render_text_fences_and_suggestion', () => {
    const src = 'First line\nsecond line\n\nUse `foo()` here.\n\n```rust\nfn a() {}\n```\n\n```suggestion\n    let x = 2;\n```';
    const { container } = render(<div>{renderText(src)}</div>);
    const paras = container.querySelectorAll('p');
    expect(paras).toHaveLength(2);
    expect(paras[0].querySelector('br')).not.toBeNull();
    expect(container.querySelector('p code')).toHaveTextContent('foo()');
    const pres = container.querySelectorAll('pre');
    expect(pres[0]).toHaveTextContent('fn a() {}');
    const sug = container.querySelector('.suggestion')!;
    expect(sug).toHaveTextContent('Suggested change');
    expect(sug.querySelector('pre')!.textContent).toBe('    let x = 2;');
    expect(parseSuggestion(src)).toEqual(['    let x = 2;']);
    expect(parseSuggestion('none')).toBeNull();
    expect(parseSuggestion('```suggestion\na\n```\n```suggestion\nb\n```')).toBeNull();
  });
});

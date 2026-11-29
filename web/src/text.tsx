/** Minimal, safe markup for descriptions and comments (R7): always React elements, never HTML. */
import { Fragment, type ReactNode } from 'react';

type Block = { kind: 'para'; lines: string[] } | { kind: 'code'; lang: string; lines: string[] };

function blocks(src: string): Block[] {
  const out: Block[] = [];
  let para: string[] = [];
  const flush = () => {
    if (para.length) out.push({ kind: 'para', lines: para });
    para = [];
  };
  const lines = src.replace(/\r\n/g, '\n').split('\n');
  for (let i = 0; i < lines.length; i++) {
    const fence = /^\s*```\s*([\w-]*)\s*$/.exec(lines[i]);
    if (fence) {
      const body: string[] = [];
      let j = i + 1;
      while (j < lines.length && lines[j].trim() !== '```') body.push(lines[j++]);
      if (j < lines.length) {
        flush();
        out.push({ kind: 'code', lang: fence[1], lines: body });
        i = j;
        continue;
      }
    }
    if (lines[i].trim() === '') flush();
    else para.push(lines[i]);
  }
  flush();
  return out;
}

function inline(line: string): ReactNode[] {
  return line.split(/(`[^`]+`)/g).map((part, i) =>
    part.length > 2 && part.startsWith('`') && part.endsWith('`') ? <code key={i}>{part.slice(1, -1)}</code> : <Fragment key={i}>{part}</Fragment>,
  );
}

export function renderText(src: string): ReactNode {
  return blocks(src).map((b, i) => {
    if (b.kind === 'code') {
      if (b.lang === 'suggestion') {
        return (
          <div key={i} className="suggestion">
            <div className="suggestion-head">Suggested change</div>
            <pre className="code">{b.lines.join('\n')}</pre>
          </div>
        );
      }
      return (
        <pre key={i} className="code text-code">
          {b.lines.join('\n')}
        </pre>
      );
    }
    return (
      <p key={i}>
        {b.lines.map((l, j) => (
          <Fragment key={j}>
            {j > 0 && <br />}
            {inline(l)}
          </Fragment>
        ))}
      </p>
    );
  });
}

/** The lines of the single suggestion block, as the server reads it (`null` for zero or several). */
export function parseSuggestion(body: string): string[] | null {
  const found = blocks(body).filter((b): b is Extract<Block, { kind: 'code' }> => b.kind === 'code' && b.lang === 'suggestion');
  return found.length === 1 ? found[0].lines : null;
}

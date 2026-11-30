import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { usePlainMode } from '../settings';
import { Frame } from './Frame';

/** The frame around code: iron, or nothing at all in plain mode. */
export function CodeSurface({ seedKey, className, children }: { seedKey: string; className?: string; children: ReactNode }) {
  const [plain] = usePlainMode();
  if (plain) return <div className={`code-surface-plain ${className ?? ''}`}>{children}</div>;
  return (
    <Frame kind="iron" seedKey={seedKey} className={`code-frame ${className ?? ''}`}>
      {children}
    </Frame>
  );
}

type Highlighter = typeof import('./highlight');
let loaded: Highlighter | null = null;

/** Loads the highlighter chunk on first use (keeps highlight.js out of the main bundle). */
function useHighlighter(): Highlighter | null {
  const [mod, setMod] = useState<Highlighter | null>(loaded);
  useEffect(() => {
    if (mod) return;
    let live = true;
    import('./highlight').then((m) => {
      loaded = m;
      if (live) setMod(m);
    });
    return () => {
      live = false;
    };
  }, [mod]);
  return mod;
}

/** Line-numbered, syntax-highlighted file contents; each number links to `#L<n>`. */
export function CodeView({ text, path }: { text: string; path?: string }) {
  const hl = useHighlighter();
  const lines = useMemo(() => {
    const all = hl ? hl.highlightLines(text, path ? hl.languageFor(path) : null) : null;
    const plain = text.split('\n');
    const out = all ?? plain;
    if (out.length > 1 && out[out.length - 1] === '') out.pop();
    return { html: all !== null, lines: out };
  }, [text, path, hl]);
  return (
    <div className="code code-view hl" role="region" aria-label="File contents">
      {lines.lines.map((l, i) => (
        <div key={i} id={`L${i + 1}`} className="cv-row">
          <a className="ln" href={`#L${i + 1}`} aria-label={`Line ${i + 1}`}>
            {i + 1}
          </a>
          {lines.html ? (
            // highlightLines returns escaped text plus highlight.js span markup only.
            <span className="cv-text" dangerouslySetInnerHTML={{ __html: l || ' ' }} />
          ) : (
            <span className="cv-text">{l || ' '}</span>
          )}
        </div>
      ))}
    </div>
  );
}

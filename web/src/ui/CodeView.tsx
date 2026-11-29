import type { ReactNode } from 'react';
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

/** Line-numbered file contents; each number links to `#L<n>`. */
export function CodeView({ text }: { text: string }) {
  const lines = text.split('\n');
  if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop();
  return (
    <div className="code code-view" role="region" aria-label="File contents">
      {lines.map((l, i) => (
        <div key={i} id={`L${i + 1}`} className="cv-row">
          <a className="ln" href={`#L${i + 1}`} aria-label={`Line ${i + 1}`}>
            {i + 1}
          </a>
          <span className="cv-text">{l || ' '}</span>
        </div>
      ))}
    </div>
  );
}

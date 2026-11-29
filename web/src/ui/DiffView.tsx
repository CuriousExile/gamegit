import { Fragment, useRef, useState, type ReactNode } from 'react';
import type { DiffLine, FileDiff, Hunk } from '../api';

export type Side = 'old' | 'new';

interface Props {
  files: FileDiff[];
  mode: 'unified' | 'split';
  /** Extra rows (comment threads) shown under a line. */
  renderLineExtras?: (file: FileDiff, line: number, side: Side) => ReactNode;
  /** Comment action on a line number; `rangeStart` when shift-clicked after another line. */
  onLineAction?: (file: FileDiff, line: number, side: Side, rangeStart?: number) => void;
  rawHref?: (file: FileDiff) => string;
}

const STATUS: Record<FileDiff['status'], string> = { added: 'added', deleted: 'deleted', modified: 'modified', renamed: 'renamed' };

function hunkHeader(h: Hunk) {
  return `@@ -${h.old_start},${h.old_lines} +${h.new_start},${h.new_lines} @@`;
}

/** The side a line is commented on: deletions on the old side, everything else on the new. */
function anchor(l: DiffLine): [number, Side] | null {
  if (l.kind === 'del') return l.old !== null ? [l.old, 'old'] : null;
  return l.new !== null ? [l.new, 'new'] : null;
}

export function fileAnchor(path: string, line: number) {
  return `${path}-L${line}`;
}

function Marker({ kind }: { kind: DiffLine['kind'] }) {
  return (
    <span className="diff-marker" aria-hidden>
      {kind === 'add' ? '+' : kind === 'del' ? '−' : ' '}
    </span>
  );
}

function Text({ line }: { line: DiffLine }) {
  return (
    <>
      {line.text || ' '}
      {line.no_newline && <span className="no-eol" title="No newline at end of file"> ⏎̸</span>}
    </>
  );
}

function FileBody({ file, mode, renderLineExtras, onLineAction, rawHref }: Omit<Props, 'files'> & { file: FileDiff }) {
  const last = useRef<{ side: Side; line: number } | null>(null);
  const shift = useRef(false);
  const lineButton = (n: number | null, side: Side, cls: string) => {
    if (n === null) return <span className={cls} />;
    if (!onLineAction) return <span className={cls}>{n}</span>;
    return (
      <button
        type="button"
        className={`${cls} ln-btn`}
        aria-label={`Comment on ${side} line ${n}`}
        onMouseDown={(e) => {
          shift.current = e.shiftKey;
        }}
        onKeyDown={(e) => {
          shift.current = e.shiftKey;
        }}
        onClick={(e) => {
          const prev = last.current;
          const ranged = (e.shiftKey || shift.current) && prev && prev.side === side && prev.line !== n;
          onLineAction(file, n, side, ranged ? Math.min(prev.line, n) : undefined);
          last.current = { side, line: n };
          shift.current = false;
        }}
      >
        {n}
      </button>
    );
  };
  const extras = (l: DiffLine) => {
    const a = anchor(l);
    if (!a || !renderLineExtras) return null;
    const node = renderLineExtras(file, a[0], a[1]);
    return node ? <div className="diff-extras">{node}</div> : null;
  };

  if (file.binary || file.too_large || file.submodule) {
    const what = file.submodule ? 'Submodule pointer changed.' : file.binary ? 'Binary file — not shown.' : 'Too large to display.';
    return (
      <div className="diff-placeholder">
        {what}{' '}
        {rawHref && !file.submodule && file.status !== 'deleted' && (
          <a href={rawHref(file)} download>
            Download
          </a>
        )}
      </div>
    );
  }
  if (file.hunks.length === 0) return <div className="diff-placeholder">No content changes (mode or rename only).</div>;

  return (
    <div className={`diff-body diff-${mode}`}>
      {file.hunks.map((h, hi) => (
        <Fragment key={hi}>
          <div className="diff-hunk">{hunkHeader(h)}</div>
          {mode === 'unified'
            ? h.lines.map((l, li) => (
                <Fragment key={li}>
                  <div className="diff-row" data-kind={l.kind} id={l.new !== null && l.kind !== 'del' ? fileAnchor(file.path, l.new) : undefined}>
                    {lineButton(l.kind === 'add' ? null : l.old, 'old', 'ln ln-old')}
                    {lineButton(l.kind === 'del' ? null : l.new, 'new', 'ln ln-new')}
                    <Marker kind={l.kind} />
                    <span className="diff-text">
                      <Text line={l} />
                    </span>
                  </div>
                  {extras(l)}
                </Fragment>
              ))
            : splitRows(h.lines).map(([left, right], ri) => (
                <Fragment key={ri}>
                  <div className="split-row" id={right && right.new !== null ? fileAnchor(file.path, right.new) : undefined}>
                    <div className="split-half" data-kind={left?.kind ?? 'empty'}>
                      {lineButton(left?.old ?? null, 'old', 'ln ln-old')}
                      <Marker kind={left?.kind ?? 'context'} />
                      <span className="split-text diff-text">{left && <Text line={left} />}</span>
                    </div>
                    <div className="split-half" data-kind={right?.kind ?? 'empty'}>
                      {lineButton(right?.new ?? null, 'new', 'ln ln-new')}
                      <Marker kind={right?.kind ?? 'context'} />
                      <span className="split-text diff-text">{right && <Text line={right} />}</span>
                    </div>
                  </div>
                  {left && left.kind === 'del' && extras(left)}
                  {right && extras(right)}
                </Fragment>
              ))}
        </Fragment>
      ))}
    </div>
  );
}

/** Pairs deletions with the additions that follow them; context lines appear on both sides. */
export function splitRows(lines: DiffLine[]): [DiffLine | null, DiffLine | null][] {
  const rows: [DiffLine | null, DiffLine | null][] = [];
  let i = 0;
  while (i < lines.length) {
    if (lines[i].kind === 'context') {
      rows.push([lines[i], lines[i]]);
      i++;
      continue;
    }
    const dels: DiffLine[] = [];
    const adds: DiffLine[] = [];
    while (i < lines.length && lines[i].kind === 'del') dels.push(lines[i++]);
    while (i < lines.length && lines[i].kind === 'add') adds.push(lines[i++]);
    for (let k = 0; k < Math.max(dels.length, adds.length); k++) rows.push([dels[k] ?? null, adds[k] ?? null]);
  }
  return rows;
}

function FileDiffView(props: Omit<Props, 'files'> & { file: FileDiff }) {
  const { file } = props;
  const [open, setOpen] = useState(true);
  return (
    <section className="diff-file" aria-label={file.path}>
      <header className="diff-file-head">
        <button
          type="button"
          className="diff-toggle"
          aria-expanded={open}
          aria-label={`${open ? 'Collapse' : 'Expand'} ${file.path}`}
          onClick={() => setOpen(!open)}
        >
          {open ? '▾' : '▸'}
        </button>
        <span className="diff-path">
          {file.old_path && file.old_path !== file.path ? (
            <>
              {file.old_path} → {file.path}
            </>
          ) : (
            file.path
          )}
        </span>
        <span className={`diff-status st-${file.status}`}>{STATUS[file.status]}</span>
        <span className="diff-stat">
          <span className="stat-add">+{file.additions}</span> <span className="stat-del">−{file.deletions}</span>
        </span>
      </header>
      {open && <FileBody {...props} />}
    </section>
  );
}

/** Unified or side-by-side diff of many files. */
export function DiffView({ files, ...rest }: Props) {
  return (
    <div className="diff-view">
      {files.map((f) => (
        <FileDiffView key={`${f.old_path ?? ''}:${f.path}`} file={f} {...rest} />
      ))}
    </div>
  );
}

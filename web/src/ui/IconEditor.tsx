import { useRef, useState, type KeyboardEvent } from 'react';
import { PALETTE_12, PALETTE_NAMES } from '../forge';

const N = 12;

/** Paints a 12 × 12 icon. Arrow keys move between pixels; Space or Enter paints. */
export function IconEditor({ value, onChange }: { value: string[]; onChange: (rows: string[]) => void }) {
  const [colour, setColour] = useState('0');
  const [focus, setFocus] = useState(0);
  const cells = useRef<(HTMLButtonElement | null)[]>([]);
  const rows = Array.from({ length: N }, (_, y) => (value[y] ?? '').padEnd(N, '.').slice(0, N));
  const paint = (i: number) => {
    const y = Math.floor(i / N);
    const x = i % N;
    const next = rows.map((r, ry) => (ry === y ? r.slice(0, x) + colour + r.slice(x + 1) : r));
    onChange(next);
  };
  const move = (i: number) => {
    setFocus(i);
    cells.current[i]?.focus();
  };
  const onKey = (e: KeyboardEvent, i: number) => {
    const x = i % N;
    const y = Math.floor(i / N);
    const to: Record<string, number | null> = {
      ArrowRight: x < N - 1 ? i + 1 : null,
      ArrowLeft: x > 0 ? i - 1 : null,
      ArrowDown: y < N - 1 ? i + N : null,
      ArrowUp: y > 0 ? i - N : null,
    };
    if (e.key in to) {
      e.preventDefault();
      const t = to[e.key];
      if (t !== null) move(t);
    } else if (e.key === ' ' || e.key === 'Enter') {
      e.preventDefault();
      paint(i);
    }
  };
  const name = (c: string) => (c === '.' ? 'empty' : PALETTE_NAMES[c]);
  const hex = Object.fromEntries(PALETTE_12);
  return (
    <div className="icon-editor">
      <div className="icon-palette" role="group" aria-label="Colours">
        <button type="button" className={`swatch ${colour === '.' ? 'active' : ''}`} aria-pressed={colour === '.'} onClick={() => setColour('.')}>
          <span className="swatch-chip swatch-empty" /> Eraser
        </button>
        {PALETTE_12.map(([c, h]) => (
          <button
            key={c}
            type="button"
            className={`swatch ${colour === c ? 'active' : ''}`}
            aria-pressed={colour === c}
            aria-label={`Colour ${c}: ${PALETTE_NAMES[c]}`}
            onClick={() => setColour(c)}
          >
            <span className="swatch-chip" style={{ background: h }} /> {PALETTE_NAMES[c]}
          </button>
        ))}
      </div>
      <div className="icon-grid" role="group" aria-label="Icon pixels">
        {rows.flatMap((r, y) =>
          [...r].map((c, x) => {
            const i = y * N + x;
            return (
              <button
                key={i}
                ref={(el) => {
                  cells.current[i] = el;
                }}
                type="button"
                className="icon-cell"
                tabIndex={i === focus ? 0 : -1}
                aria-label={`Pixel ${x + 1}, ${y + 1}: ${name(c)}`}
                style={c === '.' ? undefined : { background: hex[c] }}
                onFocus={() => setFocus(i)}
                onKeyDown={(e) => onKey(e, i)}
                onClick={() => paint(i)}
              />
            );
          }),
        )}
      </div>
    </div>
  );
}

import type { Contributions } from '../api';

const CELL = 11;
const GAP = 3;
const STEP = CELL + GAP;
const LEFT = 30;
const TOP = 18;
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** The viewer's calendar day (local time) as YYYY-MM-DD: where the calendar ends. */
export function localDay(d: Date): string {
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** Day `i` after the UTC date `from` (YYYY-MM-DD) as YYYY-MM-DD. */
function addDays(from: string, i: number): string {
  const d = new Date(`${from}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + i);
  return d.toISOString().slice(0, 10);
}

/** Intensity 0-4: 0 for none, else the quartile of this count among the person's busy days. */
export function levels(counts: number[]): (n: number) => number {
  const busy = counts.filter((c) => c > 0).sort((a, b) => a - b);
  if (busy.length === 0) return () => 0;
  const q = (p: number) => busy[Math.min(busy.length - 1, Math.floor(p * busy.length))];
  const [q1, q2, q3] = [q(0.25), q(0.5), q(0.75)];
  return (n) => (n <= 0 ? 0 : n <= q1 ? 1 : n <= q2 ? 2 : n <= q3 ? 3 : 4);
}

export const commitsLabel = (n: number, day: string) => `${n === 0 ? 'No' : n} commit${n === 1 ? '' : 's'} on ${day}`;

/** A year of days, one column per week (Sunday on top), coloured by commits that day. */
export function ContributionCalendar({ data }: { data: Contributions }) {
  const byDay = new Map(data.days.map((d) => [d.day, d.count]));
  const level = levels(data.days.map((d) => d.count));
  const total = Math.round((Date.parse(`${data.to}T00:00:00Z`) - Date.parse(`${data.from}T00:00:00Z`)) / 86_400_000) + 1;
  const weeks = Math.ceil(total / 7);
  const cells = [];
  const months: { x: number; label: string }[] = [];
  let lastMonth = -1;
  for (let i = 0; i < total; i++) {
    const day = addDays(data.from, i);
    const w = Math.floor(i / 7);
    const dow = i % 7;
    const month = Number(day.slice(5, 7)) - 1;
    if (dow === 0 && month !== lastMonth) {
      if (w < weeks - 1) months.push({ x: LEFT + w * STEP, label: MONTHS[month] });
      lastMonth = month;
    }
    const n = byDay.get(day) ?? 0;
    cells.push(
      <rect key={day} className={`cal-cell cal-l${level(n)}`} x={LEFT + w * STEP} y={TOP + dow * STEP} width={CELL} height={CELL} rx={2} role="img" aria-label={commitsLabel(n, day)}>
        <title>{commitsLabel(n, day)}</title>
      </rect>,
    );
  }
  // A month that starts less than three columns before the next one has no room for a label.
  const shownMonths = months.filter((m, i) => i === months.length - 1 || months[i + 1].x - m.x >= 3 * STEP);
  const width = LEFT + weeks * STEP;
  const height = TOP + 7 * STEP;
  return (
    <figure className="calendar">
      <figcaption className="calendar-caption">
        <strong>{data.total.toLocaleString()}</strong> commit{data.total === 1 ? '' : 's'} in the last year
      </figcaption>
      <div className="calendar-scroll">
        <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} role="group" aria-label={`Commit calendar from ${data.from} to ${data.to}`}>
          {shownMonths.map((m) => (
            <text key={`${m.x}`} x={m.x} y={11} className="cal-text">
              {m.label}
            </text>
          ))}
          {[
            ['Mon', 1],
            ['Wed', 3],
            ['Fri', 5],
          ].map(([d, row]) => (
            <text key={d} x={0} y={TOP + Number(row) * STEP + 9} className="cal-text">
              {d}
            </text>
          ))}
          {cells}
        </svg>
      </div>
      <div className="calendar-legend" aria-hidden>
        Less
        {[0, 1, 2, 3, 4].map((l) => (
          <svg key={l} width={CELL} height={CELL}>
            <rect className={`cal-cell cal-l${l}`} width={CELL} height={CELL} rx={2} />
          </svg>
        ))}
        More
      </div>
    </figure>
  );
}

import { Link } from 'react-router';
import type { Score, ScoreItem, ScoreKind } from '../api';

/** Same names as `gamegit score`. */
const KIND: Record<ScoreKind, string> = {
  added: 'added',
  behaviour_change: 'behaviour',
  refactor: 'refactor',
  moved: 'moved',
  duplicate: 'copy',
  removed: 'removed',
  fallback: 'lines',
  ignored: 'ignored',
  curve: 'curve',
  reach: 'reach',
};

export const pts = (milli: number) => (milli / 1000).toFixed(3);

export function ScoreBreakdown({
  score,
  mergeMethod,
  changesHref,
}: {
  score: Score;
  mergeMethod?: string | null;
  changesHref: (path: string, line: number) => string;
}) {
  if (mergeMethod === 'push') return <p className="score-note">Merged outside Gamegit — no XP.</p>;
  if (score.status === 'pending') return <p className="score-note">Scoring… this takes a few seconds.</p>;
  if (score.status === 'failed') return <p className="score-note" role="alert">Scoring failed: {score.error}</p>;
  if (score.status === 'too_large') return <p className="score-note">This change is too large to score{score.error ? ` (${score.error})` : ''}. It earns no points.</p>;
  if (score.status === 'none' || !score.report) return <p className="score-note">No score.</p>;
  const groups = new Map<string, ScoreItem[]>();
  for (const it of score.report.items) {
    const key = it.path || '';
    groups.set(key, [...(groups.get(key) ?? []), it]);
  }
  return (
    <div className="score">
      <div className="score-total">
        <span className="score-points">{pts(score.total_milli ?? 0)}</span> points
        <span className="score-status">{score.is_final ? `Final (scorer v${score.scorer_version})` : 'Preview — the final score is computed when the merge request merges'}</span>
      </div>
      {[...groups.entries()].map(([path, items]) => (
        <section key={path} className="score-file" aria-label={path || 'Whole change'}>
          <h3 className="score-path">{path || 'Whole change'}</h3>
          <table className="score-table">
            <tbody>
              {items.map((it, i) => (
                <tr key={i} className={`kind-${it.kind}`}>
                  <td className="score-pts">{pts(it.points_milli)}</td>
                  <td>
                    <span className="score-kind">{KIND[it.kind] ?? it.kind}</span>
                  </td>
                  <td>
                    {it.unit && <code>{it.unit}</code>}
                    {it.reasons.length > 0 && (
                      <ul className="score-reasons">
                        {it.reasons.map((r, j) => (
                          <li key={j}>
                            <span className="score-pts">{r.points_milli >= 0 ? '+' : ''}{pts(r.points_milli)}</span>{' '}
                            {r.line !== null && path && (
                              <Link to={changesHref(path, r.line)} className="oid">
                                L{r.line}
                              </Link>
                            )}{' '}
                            {r.text}
                          </li>
                        ))}
                      </ul>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      ))}
    </div>
  );
}

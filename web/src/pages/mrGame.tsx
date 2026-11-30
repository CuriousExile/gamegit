import { Link } from 'react-router';
import type { Mr, QuestRef } from '../api';
import { fmtGold, fmtXp, Gold } from '../ui/Gold';
import { questHref } from './Quests';
import { UserLink } from '../ui/Avatar';

/** What merging this merge request means for one quest (R2). */
function questNote(mr: Mr, q: QuestRef): string {
  if (q.resolved_here) return 'Resolved by this merge.';
  if (q.eligible) {
    if (mr.state !== 'open') return 'Resolved by this merge.';
    return q.bounty > 0 ? `Merging pays ${fmtGold(q.bounty)}.` : 'Merging resolves it.';
  }
  switch (q.reason) {
    case 'claimed_by_other':
      return `Claimed by ${q.assignee?.display_name ?? 'someone else'}: this merge request will not resolve it.`;
    case 'funded_by_author':
      return 'The author put gold on this quest, so this merge request will not resolve it.';
    default:
      return 'The quest is closed.';
  }
}

/** Quests the merge request closes, and whether merging resolves them. */
export function QuestsPanel({ mr, slug }: { mr: Mr; slug: string }) {
  const quests = mr.quests ?? [];
  if (quests.length === 0) return null;
  return (
    <section className="panel" aria-label="Quests">
      <h3>Quests</h3>
      <ul className="plain-list">
        {quests.map((q) => (
          <li key={q.number} className="quest-ref">
            <Link to={questHref(slug, q.number)}>
              #{q.number} {q.title}
            </Link>
            {q.bounty > 0 && <Gold amount={q.bounty} />}
            <div className="commit-meta">{questNote(mr, q)}</div>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** What the merge granted, and whether a revert took it back. */
export function RewardsPanel({ mr }: { mr: Mr }) {
  const r = mr.rewards;
  const reverts = mr.reverts ?? [];
  if (mr.state !== 'merged') return null;
  const by = r?.reverted ? (r.reverted.by_mr != null ? `!${r.reverted.by_mr}` : `commit ${r.reverted.commit?.slice(0, 10)}`) : '';
  return (
    <section className="panel" aria-label="Rewards">
      <h3>Rewards</h3>
      {r?.reverted && <p className="reverted-note">{`Reverted by ${by}: its XP and gold were taken back.`}</p>}
      {reverts.length > 0 && <p>{`Reverts ${reverts.map((n) => `!${n}`).join(', ')}. Reverts earn no XP.`}</p>}
      {mr.merge_method === 'push' && <p>Merged outside Gamegit: no XP and no gold.</p>}
      {r && r.xp.length > 0 && (
        <ul className="plain-list" aria-label="XP">
          {r.xp.map((x, k) => (
            <li key={k}>
              <UserLink user={x.user} size={16} />: {`+${fmtXp(x.xp_milli)} XP`}
            </li>
          ))}
        </ul>
      )}
      {r?.payouts.map((p) => (
        <div key={p.issue_number}>
          <div className="commit-meta">Bounty of quest #{p.issue_number}</div>
          <ul className="plain-list">
            {p.legs.map((l, k) => (
              <li key={k}>
                <UserLink user={l.user} size={16} />: {fmtGold(l.gold)}
              </li>
            ))}
          </ul>
        </div>
      ))}
      {r && r.xp.length === 0 && r.payouts.length === 0 && mr.merge_method !== 'push' && <p>No XP or gold for this merge.</p>}
    </section>
  );
}

import { Link } from "react-router";
import type { Mr } from "../api";
import { fmtGold, fmtXp, Gold } from "../ui/Gold";
import { questHref } from "./Quests";

/** Quests the merge request closes, and whether merging resolves them (R2). */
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
            <div className="commit-meta">
              {q.resolved_here
                ? "Resolved by this merge."
                : q.eligible
                  ? mr.state === "open"
                    ? q.bounty > 0
                      ? `Merging pays ${fmtGold(q.bounty)}.`
                      : "Merging resolves it."
                    : "Resolved by this merge."
                  : q.reason === "claimed_by_other"
                    ? `Claimed by ${q.assignee?.display_name ?? "someone else"}: this merge request will not resolve it.`
                    : "The quest is closed."}
            </div>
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
  if (mr.state !== "merged") return null;
  return (
    <section className="panel" aria-label="Rewards">
      <h3>Rewards</h3>
      {r?.reverted && (
        <p className="reverted-note">
          {r.reverted.by_mr != null
            ? `Reverted by !${r.reverted.by_mr}`
            : `Reverted by commit ${r.reverted.commit?.slice(0, 10)}`}
          : its XP and gold were taken back.
        </p>
      )}
      {reverts.length > 0 && (
        <p>
          Reverts {reverts.map((n) => `!${n}`).join(", ")}. Reverts earn no XP.
        </p>
      )}
      {mr.merge_method === "push" && (
        <p>Merged outside Gamegit: no XP and no gold.</p>
      )}
      {r && r.xp.length > 0 && (
        <ul className="plain-list" aria-label="XP">
          {r.xp.map((x, k) => (
            <li
              key={k}
            >{`${x.user?.display_name ?? "someone"}: +${fmtXp(x.xp_milli)} XP`}</li>
          ))}
        </ul>
      )}
      {r?.payouts.map((p) => (
        <div key={p.issue_number}>
          <div className="commit-meta">Bounty of quest #{p.issue_number}</div>
          <ul className="plain-list">
            {p.legs.map((l, k) => (
              <li
                key={k}
              >{`${l.user?.display_name ?? "someone"}: ${fmtGold(l.gold)}`}</li>
            ))}
          </ul>
        </div>
      ))}
      {r &&
        r.xp.length === 0 &&
        r.payouts.length === 0 &&
        mr.merge_method !== "push" && <p>No XP or gold for this merge.</p>}
    </section>
  );
}

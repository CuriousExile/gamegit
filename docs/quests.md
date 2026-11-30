# Quests, gold and XP

Gamegit turns merged work into a game with two currencies:

- **XP** comes from the score of every merged merge request. It decides your level and your
  place on the leaderboards. It can't be spent.
- **Gold** comes only from quest bounties. You spend it in the shop.

## Quests

Every team (and every person's own namespace) has a **Quests** page, `/<owner>/-/quests`: its issues. Anyone who can read the project (reporters
and up) can post a quest and comment on it. Switch between the **List** and the **Board**:

| Board column | Quests in it |
|---|---|
| Open | nobody has claimed them |
| Claimed | someone is working on them |
| In review | an open merge request closes them |
| Done | closed |

Maintainers add labels, milestones and can assign quests.

### Claiming

A developer claims a quest with **Claim this quest**. A quest has one assignee at a time. The
assignee can unassign themselves; the managers who funded the quest and maintainers can
unassign a stale claim.

### Bounties

Managers (people with direct reports) put gold from their budget on quests: the more gold,
the more important the quest. Several managers can add gold to the same quest. The gold waits
in the quest until it is resolved.

If a quest is closed without being resolved, every manager gets back exactly what they put
in.

### Resolving a quest

Write a closing keyword and the quest number in the **title or description** of your merge
request:

```
Closes #12
Fixes: #3, #4 and #5
```

The keywords are close, fix, resolve and implement in any form (closes, closed, fixing, …).
Only quests of the same project are linked. The merge request page lists the quests it
closes and says whether merging pays them.

When the merge request is merged in Gamegit, each linked quest is resolved and paid if it is
open and either unclaimed or claimed by the merge request's author. A quest claimed by someone
else stays open, so nobody can snipe someone else's quest. A manager can't resolve a quest
they put gold on, and a funder who reviews gets no share of that quest's bounty: budgets are
for the team, not for the manager's own wallet.

A quest that a merge resolved can't be reopened by hand; it reopens only if that merge is
reverted.

The bounty is split between the developer and the reviewers:

- Reviewers who approved the merged version share the project's **reviewer share** (10 % by
  default). The share is fixed when the quest is created.
- Each reviewer gets an equal whole number of gold; the developer gets the rest.
- Without reviewers, the developer gets everything.

Example: a bounty of 1001 gold, a 10 % share and three reviewers: the reviewers' pool is 100,
each reviewer gets 33, and the developer gets 902.

The bounty is paid even when a change is too large to score. Merges done by pushing directly
to the target branch pay nothing and resolve nothing.

## XP and levels

The author of a merged merge request gets its score as XP; every reviewer whose approval
counted gets 10 % of it. See [scoring.md](scoring.md) for how the score is computed.

| Level | XP needed | Rank |
|---|---|---|
| 1 | 0 | Apprentice |
| 2 | 100 | Apprentice |
| 3 | 300 | Apprentice |
| 4 | 600 | Apprentice |
| 5 | 1 000 | Journeyman |
| 10 | 4 500 | Adept |
| 20 | 19 000 | Expert |
| 35 | 59 500 | Master |
| 50 | 122 500 | Grandmaster |

Reaching level L needs 50 × L × (L − 1) XP; the maximum level is 99. Every repository has a
**Leaderboard** tab, for all time and the last 30 days.

## Reverts

When merged work is reverted, everything it earned is taken back exactly:

- the author's and reviewers' XP;
- the bounty gold, from the wallets it went to (a wallet may go negative);
- the quest reopens, unclaimed, with its bounty back in place.

A revert is recognised when a merge request, or a commit pushed to the original target branch,
actually undoes the code the original changed. git's `This reverts commit <id>` line (naming the
original merge commit) helps find the original, but on its own it proves nothing: a commit
that only claims to revert changes nothing. Merges that scored 0 can't be recognised as
reverted, so their bounty stays paid. A merge request that reverts something earns no XP
itself. Redoing the same code within 14 days counts as re-adding recently removed code and
earns only 10 % of the points.

## The shop

Spend gold in the **Shop**. Buying holds the gold until an admin hands the item over; until
then an admin can refund it. You can't buy while your wallet is negative.

Your **Purse** shows your wallet, your budget if you are a manager, and every movement of
gold with the quest or merge request behind it. Nobody else can see your gold.

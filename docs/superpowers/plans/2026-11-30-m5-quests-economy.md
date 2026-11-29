# Milestone 5 — Quests & Economy Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn merged work into a game:
- Issues become **quests** that managers fund with **gold**; developers claim them and resolve them with merge requests.
- Merging pays the bounty and grants **XP**. XP drives levels and per-repository leaderboards.
- Reverts take XP and gold back exactly.
- Managers receive a monthly allowance based on the org chart. Players spend gold in an admin-stocked **shop**.

**Architecture:**
- **Gold:** an immutable double-entry ledger in PostgreSQL.
  - Accounts carry a cached balance.
  - Every movement is a balanced transaction, written under row locks in ascending account order.
  - Invariants are enforced by triggers, not only by code: entries never change, each transaction sums to zero, and only the mint (and wallets, during reversals) may go negative.
- **Merges:** the M4 merge transaction (`merge_mr_tx`) grows into the single place where a merge is settled. In one database transaction it:
  - writes the final score;
  - grants XP to the author and reviewers;
  - closes the quests the MR resolves and pays their bounties;
  - reverses earlier MRs the merge reverts.
- **Background work:** an allowance worker (startup + hourly) grants each manager's monthly gold exactly once per UTC month.
- **Org chart:** managers are users with direct reports in `users.manager_id`. Admins set it in M5; LDAP sync arrives in M7.

**Tech Stack:**
- Backend: Rust 2024, axum 0.8, sqlx 0.8 (PostgreSQL), `gg-score` (`is_revert_of`).
- Frontend: React 19 + react-router 8 + TanStack Query 5, Vitest.
- No new runtime dependencies on either side.

**Spec:** `docs/superpowers/specs/2026-11-27-gamegit-design.md`. Binding sections:
- §6 (game layer, all subsections);
- §5.4 (reverts);
- §7: issues/quests, permissions, audit log;
- §9 (usability rules);
- §10 (economy constants in `gamegit.toml`);
- §11 item 5.

## Global Constraints

- **API:**
  - REST/JSON under `/api/v1`, with errors in the existing `ApiError` shape.
  - Mutations need the CSRF header or token auth, as M1's extractors enforce.
  - Non-members get **404** on project-scoped routes. Child ids (issue numbers, comment ids, label ids) are looked up *within* the project in the path.
- **Roles** (spec §7, GitLab-like):

  | Action | Who |
  |---|---|
  | Read quests, comment, open a quest | Reporter |
  | Claim a quest | Developer |
  | Edit labels, milestones, project reviewer share; close others' quests | Maintainer |
  | Fund a bounty | A *manager* (≥ 1 direct report) who is at least Reporter in the project (spec §7) |
  | Shop items, fulfilment, refunds, org chart | Site admin |

- **Gold:**
  - Integer amounts (`BIGINT`), no fractions.
  - Every movement is a ledger transaction. No code path updates a balance any other way.
  - Earned gold never expires.
  - A negative wallet blocks purchases until it is positive again (spec §6.2).
  - No manual score or XP overrides, and no admin "give gold" endpoint. Gold enters only through the allowance (or the mint, with `unlimited_gold`).
- **Economy constants** live in `gamegit.toml` under `[economy]`. Defaults:
  - `allowance_per_report = 1000` (spec: N, default 1000);
  - `rollover_months = 3` (cap = 3 × monthly income);
  - `default_reviewer_share_permille = 100` (10 %);
  - `unlimited_gold = false`.
- **XP:** the author gets the MR's final `total_milli`. Each reviewer with a valid approval at merge time gets `total_milli / 10` (spec §6.1: 10 %). XP is not spendable.
- **UI** (spec §9):
  - Dark only, high contrast: text ≥ 7:1 on code surfaces, ≥ 4.5:1 elsewhere, never red on brown.
  - Everything is keyboard-reachable.
  - Gold and XP amounts always come with a text label, never colour or icon alone.
- **Offline:** no external requests, CDNs or fonts.
- **Commits:**
  - Conventional Commits with a *why* body.
  - Trailer: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- **Tests:**
  - Run with `source "$HOME/.cargo/env"` and `DATABASE_URL=postgres://$USER@localhost/postgres`.
  - Store tests use `#[sqlx::test]`. Server tests that push use `both_backends!`.

## Rulings already made for this milestone

- **R1:** Quests are project issues, numbered per project.
  - **Closing references:** a merge request resolves `#N` of its own project when its title or description contains a closing keyword followed by issue references. The keywords are GitLab's set: `close|closes|closed|closing|fix|fixes|fixed|fixing|resolve|resolves|resolved|resolving|implement|implements|implemented|implementing`, case-insensitive. The keyword can be followed by `:` and then a list such as `#1, #2 and #3`.
  - Commit messages are not parsed: the MR text is what reviewers see.
  - Links are stored in `mr_issue_links` and refreshed whenever the MR text changes.
- **R2:** Who gets paid.
  - **Developer:** the payout goes to the **MR author**. That happens only if the quest is unassigned or assigned to the author. A quest claimed by someone else is not resolved by that MR; the MR page says so.
  - **Reviewers:** users with a valid (head-bound) approval at merge time, excluding the author.
  - **Split** (deterministic integers):
    - `pool = floor(bounty × share / 1000)`;
    - each reviewer gets `floor(pool / n)`;
    - the developer gets the rest.
    - With no reviewers, the developer gets everything.
- **R3:** Merges done by a direct push (M4 R4) resolve no quests and grant no XP or gold.
- **R4:** Revert detection runs in two ways:
  - **(a) Trailer:** a commit message line `This reverts commit <40-hex>.` names the `merge_commit_oid` or `head_oid` of a merged MR in the same repository that has a final score. It is checked when an MR is merged through Gamegit, and on pushes to that MR's **target branch** (commits `new ^old`, at most 250).
  - **(b) Restored state:** for Gamegit merges without such a trailer, `gg_score::is_revert_of` runs against the 50 most recent candidates. A candidate is merged within 90 days, has a final total > 0, is not yet reversed, and touched at least one of the same paths.

  An MR is reversed at most once, enforced by a unique key.
- **R5:** A reversal does all of this exactly, in one transaction:
  - negates every XP entry of the original;
  - reverses every payout transaction of the original (wallets → escrow);
  - inserts negated score-history rows, so the original no longer counts toward the author's anti-splitting window;
  - leaves `shape_events` untouched (user decision, 2026-11-30): re-adding code that was removed within the last 14 days stays a duplicate at ×0.1, because it isn't new work. The user accepts at most 25 % for it.
  - **reopens** each quest the original resolved, unassigned and with its escrow refilled, so it can be done again.

  The original's score row stays (it is immutable), marked as reverted.
- **R6:** An MR detected as a revert earns no XP. Its score is still computed, stored and shown. This stops revert ping-pong farming.
- **R7:** Quest payouts don't depend on the score. A `too_large` merge still pays the bounty, and grants 0 XP.
- **R8:** Levels and ranks.
  - **Levels:** reaching level L needs `50 × L × (L − 1)` XP points (L2 = 100, L3 = 300, L4 = 600, L5 = 1000, …), with a maximum of 99.
  - **Ranks:**

    | Levels | Rank |
    |---|---|
    | 1–4 | Apprentice |
    | 5–9 | Journeyman |
    | 10–19 | Adept |
    | 20–34 | Expert |
    | 35–49 | Master |
    | 50+ | Grandmaster |

  - Points are `floor(xp_milli / 1000)`.
- **R9:** XP entries carry `earned_at`. A reversal copies the original's `earned_at`, so the original drops out of whichever leaderboard window it counted in (all-time and the last 30 days).
- **R10:** The ledger.
  - **Account kinds:** `mint` (system, may be negative), `budget` (per manager), `escrow` (per issue), `wallet` (per user), `shop_escrow` (system) and `shop_spent` (system).
  - **Negative balances:** only `mint` may go negative, plus `wallet` in a `reversal` transaction. Anything else that would go negative gives `StoreError::InsufficientFunds` (409 `insufficient_gold`).
  - **Lock order:** issue rows first, then accounts in ascending id.
- **R11:** The org chart.
  - A manager is a user with at least one direct report.
  - In M5, admins set `manager_id` by hand (`manager_manual = true`). M7's LDAP sync must leave manual rows alone.
  - Self-management and cycles are rejected (400 `cycle`).
  - Removing a user's manager doesn't touch gold already granted.
- **R12:** Allowance.
  - **When:** UTC calendar months (`YYYY-MM`). The grant happens on the first worker tick of the month (at startup, then hourly).
  - **How much:**
    - `income = allowance_per_report × direct_reports`, counted at grant time;
    - `cap = rollover_months × income`;
    - the grant is `clamp(income, 0, cap − budget_balance)`.
  - **Once:** at most one grant per (manager, month), enforced by a unique key. A zero grant is still recorded.
  - Months the server was down are not paid retroactively.
- **R13:** Bounties.
  - Several managers may fund one quest, and bounties can only be raised.
  - Closing a quest without resolving it refunds each funder exactly what they contributed, ignoring the cap (spec §6.2). This happens in one transaction.
  - The reviewer share is copied from the project setting when the quest is created (spec §6.2) and never changes afterwards.
- **R14:** The board view has fixed columns derived from state, with no drag-and-drop:

  | Column | Quests in it |
  |---|---|
  | Open | Unassigned |
  | Claimed | Assigned, with no open linked MR |
  | In review | An open MR links them |
  | Done | Closed |

- **R15:** Audit: a minimal `audit_events` table records:
  - org-chart changes;
  - shop item changes;
  - fulfilment and refunds;
  - quest cancellation;
  - unassigning someone else.

  The ledger is its own audit trail for gold. The audit log UI is M7.
- **R16:** Shop icons are 12 × 12 pixel grids. Each cell is one character of `.0123456789ab`, indexing a fixed 12-colour palette (`.` is transparent). Admins draw them in a grid editor, and the icons render through the existing sprite renderer.
- **R17:** Visibility. Gold balances and ledgers are visible only to their owner and site admins. XP, levels, leaderboards and the org chart (display names only, no emails) are visible to every signed-in user.
- **R18:** With `unlimited_gold = true`, bounty funding debits `mint` instead of the manager's budget. Allowances still run. Refunds of such bounties go back to `mint`, because each refund mirrors its funding transaction.
- **R19:** Deleting a repository keeps XP and gold. `xp_entries.mr_id/repo_id`, `ledger_txns.mr_id` and `issue_id` are `ON DELETE SET NULL`. Issues are never deleted, only closed.

## Review Focus

1. **Concurrent gold movements.** Two bounties draining one budget at once, two buyers taking the last stock item, or a merge payout racing the quest's cancellation must never:
   - drive a budget or escrow negative;
   - push stock below 0;
   - pay a quest twice.

   The sum of all balances stays 0, and each balance equals the sum of its entries. Tests:
   - Task 1: `concurrent_debits_never_overdraw`, `balances_match_entries`;
   - Task 4: `cancel_racing_merge_pays_or_refunds_once`;
   - Task 7: `last_item_sold_once`.
2. **Reversal exactly once.** A revert detected at merge *and* on the following push, or a second revert of the same MR, reverses once. Tests: Task 6, `revert_detected_at_merge_and_push_reverses_once` and `second_revert_is_noop`.
3. **A revert after the gold was spent:**
   - the wallet goes negative;
   - purchases get 409 `insufficient_gold`;
   - later earnings bring it back, and buying works again.

   Test: Task 7, `negative_wallet_blocks_purchase_until_positive`.
4. **Org chart edge cases:**
   - a self-manager or a cycle is rejected;
   - the allowance runs idempotently across restarts and the month boundary, respects the cap, and gives nothing with zero reports.

   Tests: Task 2, `manager_cycles_rejected`, `allowance_once_per_month`, `allowance_respects_cap`, `allowance_month_boundary_utc`.
5. **Quest sniping and cross-project references:**
   - A quest claimed by A, resolved by B's MR with `Closes #N`, pays nobody and stays open.
   - `#N` never resolves another project's issue.
   - A closed quest is not paid again.

   Tests: Task 5, `claimed_by_other_is_not_paid`, `refs_are_project_scoped`, `closed_quest_not_paid`.

---

## File Structure

```
crates/gg-store/migrations/0003_ledger.sql     accounts, ledger_txns, ledger_entries, audit_events + triggers
crates/gg-store/migrations/0004_org.sql        users.manager_id/manager_manual, allowance_grants
crates/gg-store/migrations/0005_quests.sql     issues, labels, milestones, issue_labels, issue_comments, issue_events, mr_issue_links, projects.reviewer_share_permille, projects.next_issue_number
crates/gg-store/migrations/0006_xp.sql         xp_entries, reversals
crates/gg-store/migrations/0007_shop.sql       shop_items, purchases
crates/gg-store/src/{ledger,audit,org,issues,bounties,xp,reversals,shop}.rs
crates/gg-server/src/config.rs                 + EconomyConfig
crates/gg-server/src/game/mod.rs               levels/ranks, closing-reference parser
crates/gg-server/src/game/allowance.rs         allowance worker
crates/gg-server/src/game/rewards.rs           reviewers + revert candidates for a merge
crates/gg-server/src/game/revert.rs            trailer scan, is_revert_of candidates, push hook
crates/gg-server/src/api/{issues,bounties,shop,people,purse}.rs, api/admin.rs (+users, manager)
crates/gg-server/tests/{ledger_api,org_api,quests_api,rewards,reverts,shop_api,people_api,game_flow}.rs
web/src/api.ts                                 + types and calls
web/src/ui/{Gold,LevelBadge,PixelIcon,IconEditor,LabelChip}.tsx
web/src/pages/{Quests,Quest,NewQuest,Purse,Shop,AdminShop,Profile,Leaderboard,Guilds,AdminUsers}.tsx
docs/quests.md (players), docs/economy.md (admins/operators), docs/dev.md (+API table)
```

---

### Task 1: Ledger core

**Files:**
- Create: `crates/gg-store/migrations/0003_ledger.sql`, `crates/gg-store/src/{ledger,audit}.rs`.
- Modify: `crates/gg-store/src/lib.rs` (types, `StoreError::InsufficientFunds`), `crates/gg-server/src/error.rs` (mapping).

**Interfaces — Produces (in `gg-store`):**
- Types:
  - `pub enum AccountKind { Mint, Budget, Escrow, Wallet, ShopEscrow, ShopSpent }`, stored as lowercase snake text.
  - `pub struct Account { pub kind: AccountKind, pub owner: Option<i64> }`, with constructors `Account::mint()`, `budget(user)`, `escrow(issue)`, `wallet(user)`, `shop_escrow()`, `shop_spent()`.
  - `pub struct NewTxn { pub kind: TxnKind, pub actor_id: Option<i64>, pub issue_id: Option<i64>, pub mr_id: Option<i64>, pub purchase_id: Option<i64>, pub reverses: Option<i64>, pub memo: String, pub legs: Vec<(Account, i64)> }`.
  - `pub enum TxnKind { Allowance, Bounty, Refund, Payout, Reversal, Purchase, Fulfil, ShopRefund }`.
  - `pub struct LedgerLine { pub txn_id, pub kind: TxnKind, pub amount: i64, pub balance_after: i64, pub memo: String, pub issue_id, pub mr_id, pub purchase_id, pub actor_id, pub created_at }`.
- Errors: `StoreError::InsufficientFunds { account: String }` maps to `409 insufficient_gold` in `ApiError`.
- `pub async fn post_txn_in(conn: &mut PgConnection, t: &NewTxn) -> Result<i64>`:
  - creates missing accounts (`INSERT … ON CONFLICT DO NOTHING`);
  - locks every leg's account with `SELECT … FOR UPDATE ORDER BY id`;
  - applies the R10 negativity rule against the post-balance;
  - inserts the txn and its entries (`balance_after` included);
  - updates the balances.
  - Legs must sum to 0, every amount ≠ 0, at least 2 legs, and no account twice (`Invalid`).
- `Store::post_txn(&self, t: &NewTxn) -> Result<i64>` (its own transaction), `Store::balance(&self, a: &Account) -> Result<i64>` (0 if missing), `Store::ledger(&self, a: &Account, before_txn: Option<i64>, limit: i64) -> Result<Vec<LedgerLine>>`.
- `pub async fn audit_in(conn, actor: Option<i64>, action: &str, data: serde_json::Value) -> Result<()>` plus `Store::audit(…)`.
- **Schema:**
  - `accounts(id, kind, owner_id NULL, balance BIGINT DEFAULT 0, created_at)`, with a unique index on `(kind, COALESCE(owner_id, 0))`;
  - `ledger_txns(id, kind CHECK in TxnKind, actor_id, issue_id, mr_id, purchase_id, reverses_txn_id UNIQUE NULL, memo, created_at)`. Ids are `ON DELETE SET NULL`. The issue/purchase foreign keys are added by later migrations.
  - `ledger_entries(id, txn_id, account_id, amount CHECK <> 0, balance_after)`.
  - Triggers:
    - `ledger_entries` and `ledger_txns` reject `UPDATE`/`DELETE`, except `SET NULL` cascades (`pg_trigger_depth() > 1`, as in M4's score trigger).
    - A `DEFERRABLE INITIALLY DEFERRED` constraint trigger checks `sum(amount) = 0` per txn.
    - A check trigger rejects a negative `accounts.balance` unless `kind = 'mint'`, or `kind = 'wallet'` and the txn is a `reversal`. The trigger reads a transaction-local setting `gamegit.reversal` that `post_txn_in` sets with `set_config(…, true)`. That keeps it a second line of defence behind the Rust check.
  - `audit_events(id, actor_id NULL, action TEXT, data JSONB, at)`.

- [ ] **Step 1: Failing store tests** in `ledger.rs`:
  - `transfer_moves_balance_and_records_entries`
  - `unbalanced_txn_rejected`: legs `+5`/`−4` → `Invalid`; nothing written.
  - `overdraw_rejected_except_mint`: budget 10, debit 11 → `InsufficientFunds`; mint → wallet 1000 is fine, and mint reads −1000.
  - `wallet_may_go_negative_only_in_reversal`
  - `entries_are_immutable`: a raw `UPDATE`/`DELETE` on `ledger_entries` errors.
  - `raw_sql_cannot_unbalance`: a raw `INSERT` of one entry in a transaction fails at commit.
  - `concurrent_debits_never_overdraw`: budget 100; 20 parallel tasks each debit 10 → exactly 10 succeed, balance 0.
  - `balances_match_entries`: after a random sequence of 200 transfers (seeded), every `accounts.balance` equals the sum of its entries, and the sum of all balances is 0.
  - `ledger_pages_newest_first`
- [ ] **Step 2: Run** `cargo test -p gg-store ledger`. Expected: FAIL (module missing).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-store`. Expected: PASS, with the M4 store tests still green.
- [ ] **Step 5: Commit** `feat(store): double-entry gold ledger with trigger-enforced invariants`.

### Task 2: Org chart, economy config, allowance worker

**Files:**
- Create: `crates/gg-store/migrations/0004_org.sql`, `crates/gg-store/src/org.rs`, `crates/gg-server/src/game/{mod.rs,allowance.rs}`, `crates/gg-server/tests/org_api.rs`.
- Modify: `config.rs`, `gamegit.example.toml` (commented `[economy]` block), `state.rs` (start the worker), `api/admin.rs`, `api/mod.rs`, `crates/gg-store/src/users.rs` (`User` gains `manager_id`).

**Interfaces — Produces:**
- `config::EconomyConfig { allowance_per_report: i64, rollover_months: i64, default_reviewer_share_permille: i32, unlimited_gold: bool }` (`#[serde(default)]`, defaults from Global Constraints) and `Config.economy`. Validation rejects:
  - a negative allowance;
  - `rollover_months < 1`;
  - a share outside 0–1000.
- Store:
  - `set_manager(&self, user_id, manager_id: Option<i64>, actor_id) -> Result<()>`: rejects a cycle with `Invalid("cycle")` (a recursive CTE over the would-be ancestors, run under `LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE` so concurrent edits can't form a cycle). Sets `manager_manual = true` and writes the audit event `org.set_manager`.
  - `direct_reports(&self, manager_id) -> Result<Vec<User>>`;
  - `managers_with_report_counts(&self) -> Result<Vec<(i64, i64)>>`;
  - `org_chart(&self) -> Result<Vec<(i64 id, String username, String display_name, Option<i64> manager_id)>>`;
  - `grant_allowance(&self, manager_id, period: &str, reports: i64, per_report: i64, rollover: i64) -> Result<Option<i64 /*granted*/>>`: `None` if this period was already granted. It inserts `allowance_grants(user_id, period, reports, amount, txn_id NULL)` (unique `(user_id, period)`) and, when the amount is above 0, a `mint → budget` txn, all in one transaction.
- `game::allowance::run_once(st: &AppState, now: DateTime<Utc>) -> Result<usize>` (the number of grants made) and `game::allowance::start(st)` (tokio task: immediately, then every hour, errors logged).
- Routes:

  | Route | Access | Behaviour |
  |---|---|---|
  | `GET /admin/users` | admin | `[{id, username, display_name, email, is_admin, manager: UserRef?}]` |
  | `PUT /admin/users/{id}/manager` | admin | Body `{manager: username \| null}`; 400 `cycle` |
  | `GET /guilds` | signed-in user | `[{id, username, display_name, manager_id}]`, never email |

- [ ] **Step 1: Failing tests.** Store unit tests:
  - `manager_cycles_rejected`: self; a→b→a; a→b→c→a.
  - `allowance_once_per_month`: two `run_once` calls in the same month give one grant; the budget equals `1000 × reports`.
  - `allowance_respects_cap`: with 2 reports and a budget of 5500, the grant is 500 (cap 6000). At the cap, the grant is 0 and still recorded.
  - `allowance_month_boundary_utc`: `2026-11-30T23:59Z` and `2026-12-01T00:00Z` are two periods; `2026-12-01T00:30+01:00` (= 23:30Z on Nov 30) counts as November.
  - `no_reports_no_grant_row`

  `org_api.rs`:
  - `admin_sets_manager_and_guilds_lists_it`
  - `non_admin_cannot_set_manager`
  - `guilds_hides_email`
  - `config_rejects_bad_economy`: in `config.rs` unit tests.
- [ ] **Step 2: Run** `cargo test -p gg-store org` and `cargo test -p gg-server --test org_api`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-store && cargo test -p gg-server`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(economy): org chart with manual managers and once-per-month allowances`.

### Task 3: Quests — issues, labels, milestones, comments, claims, MR links

**Files:**
- Create: `crates/gg-store/migrations/0005_quests.sql`, `crates/gg-store/src/issues.rs`, `crates/gg-server/src/api/issues.rs`, `crates/gg-server/tests/quests_api.rs`.
- Modify:
  - `game/mod.rs`: closing-reference parser;
  - `mr/mod.rs` and `api/mrs.rs`: refresh links on create and on title/description change;
  - `api/settings.rs`: `reviewer_share_permille`;
  - `api/projects.rs`: `GET /projects/{slug}/members`.

**Interfaces — Produces:**
- `game::closing_refs(text: &str) -> BTreeSet<i64>` per R1. Leading/trailing punctuation is tolerated, `#0` and numbers above `i32::MAX` are ignored, and a keyword must be at a word boundary (`disclose #3` → none).
- **Schema:**
  - `issues(id, project_id, number, title, description, state open|closed, author_id, assignee_id NULL, milestone_id NULL, reviewer_share_permille INT, closed_by_mr_id NULL, closed_at, created_at, updated_at, UNIQUE(project_id, number))`;
  - `labels(id, project_id, name, color, UNIQUE(project_id, lower(name)))`. `color` is one of 8 fixed tokens: `ember`, `moss`, `sky`, `gold`, `rose`, `violet`, `slate`, `sand`. Each has a dark/light pair in `theme.css` with ≥ 4.5:1 contrast.
  - `milestones(id, project_id, title, due_on DATE NULL, state)`;
  - `issue_labels(issue_id, label_id)`;
  - `issue_comments(id, issue_id, author_id, body, created_at, edited_at, deleted)`;
  - `issue_events(id, issue_id, actor_id NULL, kind, data JSONB, at)`. `kind` is one of `opened`, `claimed`, `unclaimed`, `assigned`, `funded`, `closed`, `reopened`, `resolved`, `paid`, `reversed`, `refunded`.
  - `mr_issue_links(mr_id, issue_id, PRIMARY KEY both)`;
  - new columns: `projects.next_issue_number BIGINT DEFAULT 1`, `projects.reviewer_share_permille INT DEFAULT 100 CHECK 0..1000`.
  - The deferred foreign key from `ledger_txns.issue_id` to `issues` is added here.
- **Store:** `create_issue` (snapshots the project share), `issue_by_number`, `list_issues(project, filter: IssueFilter { state, label, milestone, assignee, q })`, `update_issue_text`, `set_issue_labels`, `set_milestone`, `claim_issue(issue, user)`, `set_assignee(issue, Option<user>, actor)`, `close_issue`/`reopen_issue`, label/milestone CRUD, comments CRUD, `issue_events`, `set_mr_links(mr_id, &[i64 issue ids])`, `links_for_mr`, `open_mrs_for_issue`.
  - `claim_issue` is atomic: `UPDATE … WHERE assignee_id IS NULL AND state = 'open'`; a loser gets `Conflict("claimed")`.
- **Routes** under `/projects/{slug}`:

  | Route | Roles and behaviour |
  |---|---|
  | `GET /issues?state&label&milestone&assignee&q&page` | Reporter. 50 per page. Each `IssueSummary` has `{number, title, state, author, assignee, labels, milestone, bounty, column}`, where `column` is the R14 board column. |
  | `POST /issues` | Reporter. Title 1–200 characters; description ≤ 64 KiB. |
  | `GET /issues/{n}` | `IssueDto` = summary + `{description, reviewer_share_permille, funders: [{user, amount}], linked_mrs: [{repo, number, title, state}], events, can: {claim, unclaim, assign, fund, close, edit}}` |
  | `PATCH /issues/{n}` | Edit title/description: author or Maintainer+. `labels`, `milestone`: Maintainer+. `assignee`: Maintainer+ (must be a Developer+ member). `state`: closed/open (author or Maintainer+; closing goes through Task 4's refund). |
  | `POST /issues/{n}/claim` | Developer. 409 `claimed`, 409 `closed`. |
  | `DELETE /issues/{n}/claim` | The assignee, a funder or Maintainer+. Unassigning someone else writes an audit event. |
  | `GET\|POST /issues/{n}/comments`, `PATCH\|DELETE /issues/{n}/comments/{id}` | Reporter; editing your own; deleting your own or as Maintainer+. |
  | `GET\|POST /labels`, `PATCH\|DELETE /labels/{id}` | Maintainer for mutations |
  | `GET\|POST /milestones`, `PATCH /milestones/{id}` | Maintainer for mutations |
  | `GET /members` | Reporter; `[{user, role}]` for assignee pickers |

- `ProjectSettings` gains `reviewer_share_permille`. The settings PUT accepts 0–1000 and returns 400 otherwise.
- `MrDto` gains `quests: [{number, title, state, bounty, assignee, eligible: bool, reason: Option<"claimed_by_other"|"closed">}]`.

- [ ] **Step 1: Failing tests.**
  - Unit (`game`): `closing_refs_keywords_and_lists`, `closing_refs_ignores_non_keywords` (`see #3`, `disclose #3`, `#0`, `#99999999999`).
  - `quests_api.rs`:
    - `create_list_show_issue`
    - `claim_is_exclusive`: two concurrent claims → exactly one 200, one 409.
    - `unclaim_permissions`: assignee yes; another developer 403; Maintainer yes, with an audit row written.
    - `labels_and_milestones_filter`
    - `board_columns_follow_state`: open → `open`; claimed → `claimed`; MR "Closes #1" opened → `in_review`; closed → `done`.
    - `mr_links_refresh_on_edit`
    - `refs_are_project_scoped`: an MR in project A saying `Closes #1` doesn't link B's #1.
    - `issue_routes_enforce_roles`: a non-member gets 404, a guest 403 on list, a reporter 403 on claim.
    - `reviewer_share_snapshot`: change the project share after creating the quest; the quest keeps the old value.
- [ ] **Step 2: Run** `cargo test -p gg-server game` and `cargo test -p gg-server --test quests_api`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-store && cargo test -p gg-server`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(quests): project issues with labels, milestones, claims and MR closing references`.

### Task 4: Bounties — funding, refunds, unlimited gold

**Files:**
- Create: `crates/gg-store/src/bounties.rs`, `crates/gg-server/src/api/bounties.rs`.
- Modify: `api/issues.rs` (closing refunds; `funders`/`bounty` in DTOs).
- Test: `crates/gg-server/tests/quests_api.rs` (new cases).

**Interfaces — Produces:**
- `Store::fund_issue(&self, issue_id, manager_id, amount: i64, from_mint: bool) -> Result<i64 /*txn*/>`:
  - locks the issue row (`FOR UPDATE`; it must be open, otherwise `Conflict("closed")`);
  - posts a `bounty` txn from `budget(manager)` (or `mint` per R18) to `escrow(issue)`, with `actor_id = manager`;
  - writes the issue event `funded`.
  - The amount must be 1 to 10¹².
- `Store::funders(&self, issue_id) -> Result<Vec<(i64 user, i64 amount)>>`: from `bounty` txns minus refunds (only funders with an amount > 0).
- `Store::cancel_issue(&self, issue_id, actor_id) -> Result<bool>`:
  - locks the issue (it must be open, otherwise `false`);
  - posts **one** `refund` txn per funding transaction that mirrors it (`escrow → the account the bounty came from`);
  - sets `state = closed`, clears the assignee and writes the event `refunded`/`closed` and the audit event `quest.cancel`.
- `Store::bounty(&self, issue_id) -> Result<i64>` is the escrow balance.
- **Routes:**
  - `POST /projects/{slug}/issues/{n}/bounty {amount}`:
    - the caller must be a manager (has direct reports) and Reporter+, otherwise 403 `not_a_manager`;
    - 409 `insufficient_gold` if the budget is too small;
    - 409 `closed` if the quest is closed.
  - Closing a quest via `PATCH state=closed` calls `cancel_issue`.
  - Reopening a cancelled quest starts with bounty 0.

- [ ] **Step 1: Failing tests:**
  - `manager_funds_quest`: budget −500, escrow +500, the issue shows `bounty: 500`, and `funders` lists the manager.
  - `two_managers_fund_and_cancel_refunds_each`: A 300, B 200; closing gives A +300 and B +200, escrow 0, ignoring the cap. A's budget may exceed 3 × income after the refund.
  - `non_manager_cannot_fund`: 403.
  - `overdraw_is_409`
  - `closed_quest_cannot_be_funded`
  - `unlimited_gold_funds_from_mint`: the budget is untouched, the mint is negative, and a cancel refunds the mint.
  - `concurrent_fund_and_cancel_leave_escrow_zero`: 10 parallel fundings plus one cancel. Every successful funding is either refunded or lands before the cancel; escrow is 0 after the cancel, and funding after it gets 409.
  - `cancel_racing_merge_pays_or_refunds_once`: this one is written in Task 5, once payouts exist. Leave a `#[ignore]` placeholder here and remove the ignore in Task 5.
- [ ] **Step 2: Run** `cargo test -p gg-server --test quests_api bounty`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-server`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(quests): manager-funded bounties held in escrow with exact refunds`.

### Task 5: Merge settlement — XP and quest payouts

**Files:**
- Create: `crates/gg-store/migrations/0006_xp.sql`, `crates/gg-store/src/xp.rs`, `crates/gg-server/src/game/rewards.rs`, `crates/gg-server/tests/rewards.rs`.
- Modify:
  - `crates/gg-store/src/merge_requests.rs`: `merge_mr_tx` becomes `merge_mr_tx(&self, rec: MergeRecord<'_>) -> Result<MergeSettlement>`;
  - `mr/merge.rs` and `mr/mod.rs`: the call sites;
  - `api/mrs.rs`: `MergeResp` and `MrDto.rewards`.

**Interfaces — Produces:**
- **Schema:**
  - `xp_entries(id, user_id, repo_id NULL, mr_id NULL, kind author|review|reversal, amount_milli BIGINT, earned_at, reverses_id UNIQUE NULL, created_at)`. It is immutable (same trigger pattern as the ledger) and indexed on `(repo_id, earned_at)` and `(user_id)`.
  - `reversals(original_mr_id UNIQUE, reverting_mr_id NULL, commit_oid NULL, created_at)`. The table is created here and used in Task 6.
- **Types:**
  - `pub struct MergeRecord<'a> { pub mr_id: i64, pub merged_by: Option<i64>, pub method: &'a str, pub merge_commit_oid: Option<&'a str>, pub score: Option<FinalScore>, pub history: &'a [(String, i64)], pub shapes: &'a [([u8; 16], ShapeKind)], pub rewards: Option<Rewards> }`;
  - `pub struct Rewards { pub reviewers: Vec<i64>, pub award_xp: bool, pub reverts: Vec<i64> }`;
  - `pub struct MergeSettlement { pub merged: bool, pub xp: Vec<(i64, i64)>, pub payouts: Vec<Payout>, pub reversed: Vec<i64> }`;
  - `pub struct Payout { pub issue_number: i64, pub legs: Vec<(i64 user, i64 gold)> }`.
- **Behaviour inside the existing transaction**, when `rewards` is `Some` (always for Gamegit merges, `None` for push merges, per R3):
  1. Lock the linked issues (`mr_issue_links`) `FOR UPDATE ORDER BY id`.
  2. **XP:** if `award_xp` and a final score with `total_milli > 0` exists, write an `author` entry (`total_milli`) and a `review` entry per reviewer (`total_milli / 10`), with `earned_at = merged_at`.
  3. **Quests:** for each linked issue that is open and unassigned or assigned to the author:
     - split the escrow balance per R2 and post a `payout` txn (`escrow → wallets`; legs with 0 gold are omitted);
     - set `state = closed`, `closed_by_mr_id`;
     - write the events `resolved` and `paid`.

     A bounty of 0 still resolves the quest, with no txn.
  4. **Reversals:** `reverts` is handled by Task 6. Until then it must be empty; assert it in debug builds.
- `game::rewards::reviewers(st, mr) -> Result<Vec<i64>, ApiError>`: the users counted by `valid_approvals`, excluding the author, sorted.
- `MergeResp` gains `xp: [{user, xp_milli}]` and `payouts: [{issue_number, legs: [{user, gold}]}]`. `MrDto.rewards` (merged MRs): the same shape, read back from `xp_entries` and `payout` txns, plus `reverted: {by_mr?: number, commit?: oid}?`.
- `api/mrs.rs` `quests[].eligible` (Task 3) now uses the same rule as step 3.

- [ ] **Step 1: Failing tests** (`rewards.rs`, `both_backends!`; the setup helper creates a manager with 2 reports who funds 1000 on quest #1):
  - `merge_grants_author_and_reviewer_xp`: author `total_milli`, reviewer `total_milli/10`, settled exactly once.
  - `merge_pays_quest_with_reviewer_share`: share 100‰, bounty 1000, one reviewer → developer 900, reviewer 100. Three reviewers and a bounty of 1001 → pool 100, 33 each, developer 902.
  - `no_reviewers_developer_gets_all`: `required_approvals = 0`.
  - `claimed_by_other_is_not_paid`: claimed by carol, the MR by alice → no payout, the quest stays open, and the MR shows `eligible:false, reason:"claimed_by_other"`.
  - `closed_quest_not_paid`
  - `push_merge_grants_nothing`
  - `too_large_merge_pays_gold_no_xp`: use the `Counting` backend or a profile limit to force `too_large`.
  - `cancel_racing_merge_pays_or_refunds_once`: remove the Task 4 ignore. Run a merge and a cancel in parallel 20 times on fresh quests. Each quest ends either paid (wallets +, refund 0) or refunded (budget restored, no payout), never both, and escrow is 0.
  - `stale_approval_gets_no_review_xp`
- [ ] **Step 2: Run** `cargo test -p gg-server --test rewards`. Expected: FAIL.
- [ ] **Step 3: Implement.** Update every `merge_mr_tx` caller, including the M4 store tests.
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS, with `mr_merge` and `review_flow` unchanged and still green.
- [ ] **Step 5: Commit** `feat(game): settle merges with XP for authors and reviewers and quest payouts`.

### Task 6: Reverts — exact reversal of XP and gold

**Files:**
- Create: `crates/gg-store/src/reversals.rs`, `crates/gg-server/src/game/revert.rs`, `crates/gg-server/tests/reverts.rs`.
- Modify:
  - `merge_requests.rs`: handle `rewards.reverts` inside `merge_mr_tx`;
  - `mr/merge.rs`: compute reverts before settling; `award_xp = reverts.is_empty()` (R6);
  - `git_http.rs` / `mr/mod.rs`: the push hook calls `game::revert::on_push` under the push lock, after `on_push`.

**Interfaces — Produces:**
- `pub async fn reverse_mr_in(conn, original_mr_id, reverting_mr_id: Option<i64>, commit_oid: Option<&str>) -> Result<bool>`, also exposed as `Store::reverse_mr(…)`. It does:
  1. `INSERT INTO reversals … ON CONFLICT DO NOTHING`. If nothing was inserted, return `false`.
  2. Lock the issues `closed_by_mr_id = original` (ascending).
  3. For every `xp_entries` row of the original, insert a `reversal` entry with the negated amount, the same user/repo/`earned_at` and `reverses_id`.
  4. For every `payout` txn of the original, post a `reversal` txn with negated legs and `reverses = txn` (the wallets may go negative).
  5. For every score-history row of the original, insert a negated row with the same `merged_at`.
  6. Reopen those issues (open, unassigned, `closed_by_mr_id` NULL) with the event `reversed`.
  7. Return `true`.
- `game::revert::trailer_targets(messages: &[String]) -> BTreeSet<ObjectId>`: the `This reverts commit <40-hex>` lines (git's exact wording, with an optional trailing `.`, `,` or text). Abbreviated ids are ignored.
- `game::revert::candidates_for_merge(st, ctx, mr, report: Option<&ScoreReport>) -> Result<Vec<i64>, ApiError>`, per R4:
  - **Trailer:** read `head ^base` commits (≤ 250) and map trailer oids to merged MRs of this repository whose `merge_commit_oid` or `head_oid` matches and which have a final score.
  - **Restored state:** otherwise, if `report` is ready, run `is_revert_of(original_report, report)` over the R4 candidate set. Store query: `revert_candidates(repo_id, since, paths: &[String], limit 50)`.
- `game::revert::on_push(st, ctx, updates)`: for each `refs/heads/B` update with a new value, scan `new ^old` (≤ 250). For a newly created branch, scan `new` excluding the tips of all other branches, with the same cap. Every trailer target that is a merged MR with `target_branch = B` → `reverse_mr(original, None, Some(commit))`.
- `ScoreDto` / `MrDto` show `reverted` on the original; on the reverting MR, `reverts: [number]` and the note "Reverts earn no XP".

- [ ] **Step 1: Failing tests** (`reverts.rs`, `both_backends!`):
  - `git_revert_via_mr_reverses_xp_and_gold`: after merging quest MR !1, the client runs `git revert -m 1 <merge>` on a branch, opens !2 and merges it. Expected:
    - author and reviewer XP net 0;
    - wallets back to their earlier balances;
    - quest #1 reopened, unassigned, escrow 1000;
    - !2 earns 0 XP;
    - !1 shows `reverted.by_mr = 2`.
  - `revert_pushed_directly_reverses`: `git revert` pushed straight to main → the reversal has `commit` set.
  - `revert_on_other_branch_does_nothing`: the revert commit is pushed to `topic` only → no reversal.
  - `restored_state_without_trailer_is_detected`: a hand-written MR that restores the old code.
  - `revert_detected_at_merge_and_push_reverses_once`: the !2 merge's own `on_push` sees the trailer again → still exactly one reversal row and one set of negations.
  - `second_revert_is_noop`
  - `reverted_work_redone_scores_low`: re-adding the reverted function in !3 within 14 days earns at most 25 % of !1's points (today ×0.1, duplicate of recently removed code).
  - `leaderboard_window_drops_reverted`: in Task 8 this is asserted through the API. Here, assert the `xp_entries` sum per (repo, `earned_at ≥ 30 days ago`) is 0 for the author.
- [ ] **Step 2: Run** `cargo test -p gg-server --test reverts`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(game): detect reverts and reverse their XP, gold and quests exactly once`.

### Task 7: Shop

**Files:**
- Create: `crates/gg-store/migrations/0007_shop.sql`, `crates/gg-store/src/shop.rs`, `crates/gg-server/src/api/shop.rs`, `crates/gg-server/tests/shop_api.rs`.

**Interfaces — Produces:**
- **Schema:**
  - `shop_items(id, name, description, icon TEXT[12], price BIGINT CHECK > 0, stock INT NULL CHECK ≥ 0, per_user_limit INT NULL CHECK ≥ 1, active BOOL, created_at, updated_at)`;
  - `purchases(id, item_id, user_id, price BIGINT, state pending|fulfilled|refunded, note TEXT, created_at, decided_at, decided_by)`.
  - The `ledger_txns.purchase_id` foreign key is added here.
- `game::validate_icon(rows: &[String]) -> Result<(), ApiError>`: exactly 12 rows of 12 characters from `.0123456789ab` (R16).
- **Store:**
  - `buy(&self, item_id, user_id) -> Result<Purchase>`. In one transaction:
    1. lock the item (it must be active, otherwise `Invalid("inactive")`);
    2. check `stock > 0` (`Conflict("sold_out")`);
    3. count the user's non-refunded purchases against `per_user_limit` (`Conflict("limit")`);
    4. insert the purchase and post a `purchase` txn `wallet → shop_escrow`;
    5. decrement the stock.

    `InsufficientFunds` comes from the ledger, so a negative or short wallet is refused without a special case.
  - `fulfil(&self, purchase_id, admin_id)`: `shop_escrow → shop_spent`.
  - `refund(&self, purchase_id, admin_id)`: `shop_escrow → wallet`, stock +1 if the item is stocked.

  Both need the purchase to be `pending` (`Conflict("decided")`) and write audit events. Item CRUD writes `shop.item_*` audit events.
- **Routes:**

  | Route | Access | Behaviour |
  |---|---|---|
  | `GET /shop/items` | signed-in user | Active items for users, all items for admins |
  | `POST /shop/items` | admin | Create an item |
  | `PATCH /shop/items/{id}` | admin | Edit an item (price changes don't affect existing purchases) |
  | `POST /shop/items/{id}/buy` | signed-in user | 201 `Purchase`; 409 `insufficient_gold \| sold_out \| limit`; 400 `inactive` |
  | `GET /shop/purchases` | signed-in user | Your own purchases (`?all=1` for admins: every purchase, filterable by `state`) |
  | `POST /shop/purchases/{id}/fulfil` | admin | Mark it fulfilled |
  | `POST /shop/purchases/{id}/refund` | admin | Refund it |

- [ ] **Step 1: Failing tests:**
  - `admin_creates_item_user_buys`: wallet −price, `shop_escrow` +price, stock −1.
  - `fulfil_and_refund`: a refund restores the wallet and the stock; deciding twice → 409.
  - `last_item_sold_once`: stock 1, 10 concurrent buyers with enough gold → exactly one 201 and nine 409 `sold_out`.
  - `per_user_limit_counts_unrefunded`
  - `negative_wallet_blocks_purchase_until_positive`: drive a wallet to −100 through a Task 6 reversal (reuse the `reverts.rs` helpers via `tests/common`). A purchase gets 409; after a payout of 500 the purchase succeeds.
  - `icon_validation`: 11 rows, a 13-character row, or a `z` character → 400.
  - `non_admin_cannot_manage_shop`
- [ ] **Step 2: Run** `cargo test -p gg-server --test shop_api`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(shop): admin-stocked shop with escrowed purchases, fulfilment and refunds`.

### Task 8: Purse, profiles, levels, leaderboards

**Files:**
- Create: `crates/gg-server/src/api/{people,purse}.rs`, `crates/gg-server/tests/people_api.rs`.
- Modify: `game/mod.rs` (levels), `crates/gg-store/src/xp.rs` (queries).

**Interfaces — Produces:**
- `game::level(points: i64) -> Level { level: u32, rank: &'static str, floor: i64, next: Option<i64> }` per R8. Negative points are treated as 0.
- **Store:**
  - `xp_total(user) -> i64`;
  - `xp_recent(user, limit 20) -> Vec<XpLine { mr: Option<(repo, number, title)>, kind, amount_milli, earned_at }>`;
  - `leaderboard(repo_id, since: Option<DateTime>, limit 50) -> Vec<(user_id, xp_milli)>`: sums per user, drops users with ≤ 0, ordered by xp desc then user id.
- **Routes:**

  | Route | Access | Response |
  |---|---|---|
  | `GET /me/purse` | owner only (R17) | `{wallet, budget?, is_manager, direct_reports, monthly_income, cap, last_grant: {period, amount}?, entries: [LedgerLine] (wallet+budget merged, newest first, 50, ?before)}` |
  | `GET /users/{username}` | signed-in user | `{user: UserRef, level: Level, xp_milli, recent: [XpLine], manager: UserRef?, reports: [UserRef]}` |
  | `GET /projects/{slug}/repos/{name}/leaderboard?window=all\|30d` | Reporter | `[{rank, user, xp_milli, level}]` |

  `GET /me` keeps its shape. The header uses `/me/purse` plus `/users/{me}`.
  - `/users/{username}`: no email, no gold.
  - `/leaderboard`: non-members get 404.

- [ ] **Step 1: Failing tests:**
  - Unit: `level_thresholds` (0 → L1 Apprentice, 99 → L1, 100 → L2, 300 → L3, 1000 → L5 Journeyman, huge → 99 Grandmaster, negative → L1).
  - `people_api.rs`:
    - `purse_is_private`: `/me/purse` returns only the caller's own accounts; no route takes another user's id for a purse; `/users/{name}` has no `gold`, `wallet` or `email` field.
    - `purse_shows_budget_for_managers`
    - `leaderboard_all_and_30d`: craft `xp_entries` with an `earned_at` 40 days ago through a store test helper → present in `all`, absent in `30d`.
    - `leaderboard_window_drops_reverted`: from Task 6's scenario, the author is absent from `30d` and `all`.
    - `leaderboard_requires_membership`
- [ ] **Step 2: Run** `cargo test -p gg-server --test people_api` and `cargo test -p gg-server game::tests`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(game): purse, player profiles with levels and per-repository leaderboards`.

### Task 9: Web — quest list, board, quest page

**Files:**
- Create:
  - `web/src/pages/{Quests,Quest,NewQuest}.tsx`;
  - `web/src/ui/{Gold,LabelChip}.tsx`;
  - test `web/src/pages/quests.test.tsx`.
- Modify:
  - `web/src/api.ts`;
  - `web/src/App.tsx` (routes);
  - `web/src/pages/Project.tsx` (a "Quests" plaque with the open count);
  - `web/src/pages/ProjectSettings.tsx` (labels, milestones, reviewer share);
  - `web/src/pages/MergeRequest.tsx`: a quests panel before merge; after merge, the rewards (XP per person, gold per person) and the "reverted" banner;
  - `web/src/ui/theme.css` (label colour tokens).

**Interfaces — Produces:**
- **Routes:**
  - `/p/:slug/quests?view=list|board&state&label&milestone&assignee&q`
  - `/p/:slug/quests/new`
  - `/p/:slug/quests/:number`
- `<Gold amount label?>`: the coin sprite plus the formatted integer (`12 345 gold`), with the text always present.
- `<LabelChip label>`: the colour token pair plus the name text.
- **Quest list:** rows show the number, title, labels, assignee, bounty and state.
- **Board:** the four R14 columns as `<section aria-label>`, each card a link.
- **Quest page:**
  - the description through `text.tsx`;
  - a sidebar with the bounty, a funders list, the reviewer share, assignee and claim/unclaim buttons, labels and milestone pickers (Maintainer), and a fund form (managers only, showing the budget from `/me/purse`);
  - the event timeline interleaved with comments.
- **Buttons appear only when `can.*` allows them.** A 409 shows the server message in a `Notice`.

- [ ] **Step 1: Failing Vitest tests:**
  - `quest_list_filters_round_trip_in_query`
  - `board_groups_by_column`
  - `claim_button_only_when_allowed`
  - `fund_form_shows_budget_and_handles_insufficient_gold`
  - `mr_page_shows_ineligible_reason`: "claimed by carol: this merge request will not resolve it".
  - `mr_page_shows_rewards_after_merge`
  - `label_chip_contrast`: extend the a11y contrast test; each label token pair ≥ 4.5:1.
- [ ] **Step 2: Run** `cd web && npx vitest run`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cd web && npx vitest run && npx tsc -b --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(web): quest list, board and quest pages with bounties and claims`.

### Task 10: Web — purse, shop, profiles, leaderboards, header

**Files:**
- Create:
  - `web/src/pages/{Purse,Shop,AdminShop,Profile,Leaderboard}.tsx`;
  - `web/src/ui/{LevelBadge,PixelIcon,IconEditor}.tsx`;
  - test `web/src/pages/game.test.tsx`.
- Modify:
  - `App.tsx`: routes, plus header plaques "Shop", "Purse" and "Guilds", and a level badge and gold next to the user name;
  - `RepoHeader.tsx`: a "Leaderboard" tab;
  - `forge/sprites.ts`: `PALETTE_12` and a renderer for R16 grids.

**Interfaces — Produces:**
- **Routes:** `/purse`, `/shop`, `/admin/shop`, `/u/:username`, `/p/:slug/r/:name/leaderboard?window=all|30d`.
- `<PixelIcon rows scale>` renders through the forge, cached by the joined rows.
- `<IconEditor value onChange>` is a 12 × 12 grid of buttons with arrow-key navigation, a palette picker (each swatch with a text name) and space/enter to paint.
- `<LevelBadge level rank>`, e.g. "Lv 4 · Apprentice".
- **Purse:** wallet and budget as `<Gold>`, and a manager block (reports, monthly income, cap, last grant). The ledger table has date, kind, memo (with links to quest/MR), the amount (+/− in text) and the balance after.
- **Shop:**
  - an item grid with icon, name, description, price, stock and a buy button;
  - buying asks for confirmation through a focus-trapped dialog;
  - a negative or short wallet disables buying, with the reason in text;
  - a "My purchases" list.
- **AdminShop:** an item form with `IconEditor`, and a pending purchases queue with fulfil/refund.
- **Profile:** level and progress (a vial meter labelled "340 / 600 XP"), recent XP, manager and reports.
- **Leaderboard:** a table with rank, player, level and XP, plus the window toggle.

- [ ] **Step 1: Failing Vitest tests:**
  - `purse_shows_wallet_budget_and_ledger`
  - `shop_buy_confirms_and_shows_insufficient_gold`
  - `icon_editor_keyboard_paints_and_emits_rows`: arrow keys plus space change the cell and `onChange` gets 12 × 12 rows.
  - `leaderboard_window_toggle`
  - `profile_progress_label`
  - `header_shows_level_and_gold`
- [ ] **Step 2: Run** `cd web && npx vitest run`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cd web && npx vitest run && npx tsc -b --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(web): purse, shop, player profiles, leaderboards and header stats`.

### Task 11: Web — guilds (org chart) and admin users

**Files:**
- Create: `web/src/pages/{Guilds,AdminUsers}.tsx`, test `web/src/pages/guilds.test.tsx`.
- Modify: `App.tsx` (routes `/guilds`, `/admin/users`; an "Admin" plaque only for admins), `api.ts`.

**Interfaces — Produces:**
- **Guilds:** the org chart as nested guild banners. Each manager is a "guild master" with their direct reports (nested for managers below managers). It is built from `/guilds` client-side:
  - Users without a manager and without reports are listed under "Wanderers".
  - The markup is nested `<ul>` with `aria-label`, so the structure is readable without the art.
- **AdminUsers:**
  - the user table with a manager picker per row (a select of users);
  - the server's 400 `cycle` is shown as "That would make X their own manager";
  - a small create-user form for the existing `POST /admin/users` (M1 built the endpoint but no UI).

- [ ] **Step 1: Failing Vitest tests:**
  - `guilds_nest_managers_and_wanderers`
  - `admin_sets_manager_and_shows_cycle_error`
  - `admin_links_hidden_for_non_admins`
- [ ] **Step 2: Run** `cd web && npx vitest run`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cd web && npx vitest run && npx tsc -b --noEmit && npm run build`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(web): guild org chart and admin user management`.

### Task 12: End-to-end flow, docs, live check

**Files:**
- Create: `crates/gg-server/tests/game_flow.rs`, `docs/quests.md`, `docs/economy.md`.
- Modify: `docs/dev.md` (API table, `[economy]` config, the allowance worker), `docs/scoring.md` (link to `quests.md` for XP), `gamegit.example.toml`.

- [ ] **Step 1: Write `game_flow`** (`both_backends!`). The whole loop:
  1. The admin sets up a manager with two reports; the allowance runs.
  2. The manager opens and funds quest #1 (1000).
  3. A developer claims it, pushes a branch and opens an MR with "Closes #1".
  4. A reviewer approves, and the MR is merged.
  5. Check that the XP, wallets (900/100), quest closure, leaderboard and purse are all consistent.
  6. The developer buys a shop item; the admin fulfils it.
  7. A revert MR is merged. The XP is netted to 0, the developer's wallet is negative, and quest #1 is reopened.

  Across the whole run, the global ledger sum is 0 and every balance equals its entries.
- [ ] **Step 2: Run** `cargo test -p gg-server --test game_flow`. Expected: PASS. It integrates finished work, so a RED step isn't expected; ledger that.
- [ ] **Step 3: Write the docs.**
  - `docs/quests.md` (players): quests, claiming, closing keywords, bounty split, XP and levels table, reverts, shop.
  - `docs/economy.md` (admins and operators): the org chart, the allowance and cap with a worked example, unlimited gold, fulfilling purchases, the ledger as the audit trail.
- [ ] **Step 4: Full verification:** `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cd web && npx vitest run && npx tsc -b --noEmit && npm run build`. Expected: all PASS.
- [ ] **Step 5: Live check.** Rebuild, restart the dev server on 3077 and seed a demo:
  - a manager with reports;
  - a funded quest in `gateway`;
  - a merged MR paying it;
  - one shop item.

  Screenshot at 1440 × 900 into `.playwright-mcp/`: the quest board, the quest page, the MR rewards, the purse, the shop and guilds. Fix the readability issues you find.
- [ ] **Step 6: Commit** `test(game): end-to-end quest economy flow; docs for players and operators`.

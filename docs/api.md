# API and server behaviour

All routes are JSON under `/api/v1`. Each section ends with the behaviour that operators and
client authors should know.

## Code and review

Revisions and paths are always query parameters, because branch names contain `/`. Project
routes give **404** to non-members, including routes that name a child object by id.
**Public** repositories are the exception: every signed-in user reads them (code, commits,
merge requests, comments, leaderboard, git fetch) as a guest, so writes answer **403**;
quests and settings stay member-only.

| Route | Who | What |
|---|---|---|
| `GET /projects/{p}/repos/{r}/branches` | reporter | branch tips |
| `GET …/tree?rev&path`, `…/blob?rev&path` | reporter | directory listing; file text (≤ 1 MiB, binary detected like git) |
| `GET …/raw?rev&path` | reporter | file bytes: `text/plain` or an attachment, `nosniff`, `sandbox` CSP |
| `GET …/commits?rev&path&page`, `…/commits/{oid}` | reporter | history (50 per page); one commit with its diff |
| `GET …/compare?base&head` | reporter | commits since the merge base and the diff |
| `GET/POST …/mrs`, `GET/PATCH …/mrs/{n}` | reporter / developer | list, open, show, edit, close and reopen |
| `GET …/mrs/{n}/diff`, `…/commits`, `…/score` | reporter | MR diff, commits, preview or final score (read-only) |
| `GET/POST …/mrs/{n}/comments`, `PATCH/DELETE …/comments/{id}` | reporter | threads and inline comments |
| `POST …/comments/{id}/resolve`, `…/apply` | see [reviewing.md](reviewing.md) | resolve a thread; apply a suggestion |
| `POST/DELETE …/mrs/{n}/approve` | developer | approve at the current head, or revoke |
| `POST …/mrs/{n}/merge {method, message?}` | developer | `merge`, `squash` or `ff` |
| `GET/PUT /projects/{p}/settings` | reporter / maintainer | required approvals, allowed merge methods |

Diffs are computed on the server from blobs, so both git modes render the same hunks. The
limits are 1 MiB per side, 20 000 changed lines per file and 300 files with hunks per response.

### Behaviour operators should know

- **Blame** is not available yet.
- **Protected branches** are not available yet. A direct push to a target branch is allowed
  but earns no score: the MR is closed as merged by push.
- **Pipelines** don't exist yet, so nothing gates merges besides approvals.
- **Approvals** are tied to the head they approved; any new head makes them stale.
- **Comment markup** is plain text with `` `code` ``, fenced blocks and `suggestion` blocks,
  rendered without HTML.
- **Merge order:** the target ref moves first, then one transaction records the merge, its
  final score and its history. If that transaction fails after the ref moved, the error is
  logged, and the next push or MR page load marks the MR as merged by push, without a score.
- **Scoring:** previews run in a background worker (2 jobs at a time). Known unit shapes of
  the last 8 base trees are cached in memory, and a restart just recomputes them.

## Quests and economy

Gold amounts are whole numbers; XP is in milli-points (`xp_milli`).

| Route | Who | What |
|---|---|---|
| `GET\|POST /projects/{p}/issues` | reporter | quests (`?state&label&milestone&assignee&q&page`, 50 per page); open a quest |
| `GET\|PATCH /projects/{p}/issues/{n}` | reporter / author or maintainer | quest with funders, linked MRs, events, `can`; edit, close (refunds), reopen, labels, milestone, assignee |
| `POST\|DELETE …/issues/{n}/claim` | developer / assignee, funder, maintainer | claim; unassign |
| `POST …/issues/{n}/bounty` | managers (reporter+) | `{amount}` from the budget into escrow |
| `…/issues/{n}/comments[/{id}]` | reporter | quest comments |
| `/projects/{p}/labels`, `/projects/{p}/milestones` | reporter / maintainer | list; manage |
| `GET /projects/{p}/members` | reporter | members and roles |
| `GET /projects/{p}/repos/{r}/leaderboard?window=all\|30d` | reporter | XP ranking |
| `GET /me/purse` | the user | wallet, budget, allowance info, ledger (`?before`) |
| `GET /users/{name}` | signed in | level, XP, recent XP, manager, reports (no gold, no email) |
| `GET /guilds` | signed in | org chart (no email) |
| `GET /shop/items`, `POST …/items/{id}/buy`, `GET /shop/purchases` | signed in | shop |
| `POST\|PATCH /shop/items`, `POST /shop/purchases/{id}/fulfil\|refund`, `GET /shop/purchases?all=1` | admin | stock and hand over |
| `GET /admin/users`, `PUT /admin/users/{id}/manager` | admin | org chart |

Merge request responses gain `quests` (with `eligible`/`reason`), `rewards` (XP and payouts,
`reverted`) and `reverts`. The merge response also carries `xp` and `payouts`.

### Behaviour operators should know

- **Allowance worker:** runs at startup and hourly; one grant per manager and UTC month,
  enforced by a unique row. Constants are in `[economy]` (see [economy.md](economy.md)).
- **Ledger invariants** are enforced by the database as well as the server: immutable
  entries, balanced transactions, cached balances equal to the newest entry, and no negative
  balances except the mint and wallets during a reversal.
- **Merge settlement:** XP, quest payouts and reversals are written in the same transaction
  as the final score. Quest rows are locked before accounts, so a payout racing a quest
  cancellation settles exactly one way.
- **Reverts** are detected at merge time and on pushes to the original target branch (existing
  branches only). A `This reverts commit` trailer must name the original merge commit, and the
  change must pass `gg_score::is_revert_of` against the original's report. Each merge request
  is reversed at most once.
- **Settlement retries:** `merge_mr_tx` is retried up to 3 times on deadlocks, serialization
  failures and pool timeouts; it only acts on an open merge request, so retries are safe.

## People and owners

Every user owns a namespace (a project with `kind = 'user'`, slug = lowercase username);
teams are projects with `kind = 'team'`. Both share the first URL segment, in the web app
(`/<owner>/<repo>/…`, `/<owner>/-/quests`) and in git URLs, so a new user or team can't take
an existing name (409 `taken`) or a reserved word (`admin`, `api`, `search`, `settings`, …;
see `slug::RESERVED`).

| Route | Who | What |
|---|---|---|
| `GET /owners/{name}` | anyone | user namespace or team, my role there, and the repositories I may read |
| `GET /repos[?scope=member]` | anyone | every repository I may read, or only those of projects I belong to |
| `POST /projects/{p}/repos` | maintainer | `{name, visibility?: private\|public, description?}`; omitted visibility is private |
| `PATCH /projects/{p}/repos/{r}` | maintainer | change visibility and description |
| `PATCH /me` | self | `{display_name?, bio?}` (1–100 and ≤ 500 characters) |
| `PUT\|DELETE /me/avatar` | self | raw picture body, ≤ 512 KiB (413 above); PNG, JPEG, GIF or WebP by magic bytes |
| `GET /users/{u}/avatar` | anyone | the picture, `nosniff`, `default-src 'none'` CSP; 404 when none |
| `GET /avatars` | anyone | `[{username, version}]` for everyone with a picture (cache busting) |
| `GET /users/{u}` | anyone | profile: level, XP, guild, bio, avatar version, readable repositories |
| `GET /users/{u}/contributions?to=YYYY-MM-DD` | anyone | 53 weeks of commit counts (from a Sunday), total, readable repositories committed to |
| `GET /search?q=` | anyone | up to 8 each of users (no emails), teams, readable repositories (names starting with `q` first), quests in my projects, readable merge requests; all filtered and limited in PostgreSQL |

### Behaviour operators should know

- **Commit activity** is indexed from branch updates (pushes and merges, ≤ 5000 commits per
  ref) and, once per repository, from existing branches at startup (`activity_indexed`).
  Commits count for the user whose email matches the author email (case-insensitive) when
  read, so history pushed before an account existed counts once it does. Each commit counts
  on the author's own day (git stores the author's UTC offset), and the calendar ends on the
  viewer's local day (the web app sends `to`).
- **Counts include private repositories** as bare numbers (like GitHub); their names only
  appear to people who may read them.
- **New repositories** are private when the API call omits `visibility`; the web form
  defaults to public.

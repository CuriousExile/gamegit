# Development setup

Everything runs locally, without Docker and without internet at runtime.

## Prerequisites

- Rust (stable) via rustup: `curl https://sh.rustup.rs -sSf | sh`, then `source "$HOME/.cargo/env"`
- PostgreSQL 17: `brew install postgresql@17 && brew services start postgresql@17` (Linux: distro package)
- Node.js 22+ and npm (frontend)
- `git` (needed for the `git-binary` mode and for the test-suite's git client)

## Database for tests

Tests use `#[sqlx::test]`, which creates and drops an isolated database per test:

```sh
export DATABASE_URL=postgres://$USER@localhost/postgres
cargo test --workspace
```

## Frontend

```sh
cd web && npm install && npm run dev
```

## Running gamegit locally

```sh
cp gamegit.example.toml gamegit.toml           # adjust listen/public_url/data_dir/database_url
createdb gamegit                                 # once
(cd web && npm run build)                        # UI is embedded into the binary at compile time
cargo run -p gg-server -- migrate --config gamegit.toml
cargo run -p gg-server -- admin create-user --config gamegit.toml \
    --username root --email root@example.test --password 'change-me-please' --admin
cargo run -p gg-server -- serve --config gamegit.toml
```

For UI work, run the server and `cd web && npm run dev`; Vite proxies `/api` and git URLs to
`127.0.0.1:3000` (change `backend` in `web/vite.config.ts` if your server listens elsewhere).
Alternatively set `web_dir = "./web/dist"` in the config to serve the built UI from disk.

Git over HTTP: `git clone http://<user>@host:port/<project>/<repo>.git`; use your password or a
personal access token (Tokens page) when git asks.

## Git modes

`git_mode` in `gamegit.toml` selects how repositories are served:

- `native` (default): the built-in implementation (`crates/gg-git`). No `git` binary is needed on the
  server. It supports smart HTTP protocol v2 and v0: clone, fetch, shallow clone and `--depth`
  refetches, push, force-push, deletes, tags and atomic pushes. `git fetch --deepen` and
  `--shallow-since` are not supported yet; use `--depth N` or `--unshallow`.
- `git-binary`: delegates to the installed `git` (2.38 or newer, needed for server-side merges).

Both modes use git's own on-disk layout under `<data_dir>/repos/<id>.git`, so you can switch at any
time with a server restart. Every git-over-HTTP test runs against both modes
(`crates/gg-server/tests/git_http.rs`), and `tests/backend_conformance.rs` checks that both give
identical diffs, merge bases and merges.

Repack repositories (one deltified pack each; unreachable objects are kept):

```sh
cargo run -p gg-server -- admin repack --config gamegit.toml                      # all repositories
cargo run -p gg-server -- admin repack --config gamegit.toml --repo guild/castle  # one
```

Repacking is safe while the server runs: it only removes packs and loose objects it has already
copied into the new pack, and readers re-scan the pack directory on a miss.

## Scoring engine (`gg-score`)

Try the scorer on any local repository; no server or database needed:

```sh
cargo run -p gg-server -- score --repo path/to/repo main my-branch          # explained breakdown
cargo run -p gg-server -- score --repo path/to/repo main my-branch --json   # full report
```

It scores `merge-base(main, my-branch)..my-branch`, which is the range a merge request covers.

The golden corpus lives in `crates/gg-score/tests/corpus/<language>/<case>/{before,after}/`:

- `case.toml` pins `total` (exact) or `min`/`max` (points) for a case.
- `<language>/relations.toml` pins orderings (`refactor < small_feature`) and near-equality
  (`clean ~ convoluted`, within 30 %).
- `snapshots.txt` pins every exact total. When a change alters scores on purpose, bump
  `SCORER_VERSION` in `crates/gg-score/src/profile.rs`, then refresh:

```sh
UPDATE_SNAPSHOTS=1 cargo test -p gg-score --test corpus
```

A failing corpus run prints every case's itemized breakdown, which is the fastest way to
see why a number moved. Language specifics live in tables under `crates/gg-score/src/lang/`.
Rules for players are in [scoring.md](scoring.md).

## Code and review API

All routes are JSON under `/api/v1`. Revisions and paths are always query parameters, because
branch names contain `/`. Project routes give **404** to non-members, including routes that
name a child object by id. **Public** repositories are the exception: every signed-in user
reads them (code, commits, merge requests, comments, leaderboard, git fetch) as a guest, so
writes answer **403**; quests and settings stay member-only.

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
| `POST …/comments/{id}/resolve`, `…/apply` | see `docs/reviewing.md` | resolve a thread; apply a suggestion |
| `POST/DELETE …/mrs/{n}/approve` | developer | approve at the current head, or revoke |
| `POST …/mrs/{n}/merge {method, message?}` | developer | `merge`, `squash` or `ff` |
| `GET/PUT /projects/{p}/settings` | reporter / maintainer | required approvals, allowed merge methods |

Diffs are computed on the server from blobs, so both git modes render the same hunks. The
limits are 1 MiB per side, 20 000 changed lines per file and 300 files with hunks per response.

### Behaviour operators should know

- **Blame** is not available yet (planned for the hardening milestone).
- **Protected branches** arrive with the enterprise milestone. Until then, a direct push to a
  target branch is allowed but earns no score: the MR is closed as merged by push.
- **Pipelines** don't gate merges until CI lands.
- **Approvals** are tied to the head they approved; any new head makes them stale.
- **Comment markup** is plain text with `` `code` ``, fenced blocks and `suggestion` blocks,
  rendered without HTML.
- **Merge order:** the target ref moves first, then one transaction records the merge, its
  final score and its history. If that transaction fails after the ref moved, the error is
  logged, and the next push or MR page load marks the MR as merged by push, without a score.
- **Scoring:** previews run in a background worker (2 jobs at a time). Known unit shapes of
  the last 8 base trees are cached in memory, and a restart just recomputes them.

## Quests and economy API

All under `/api/v1`. Gold amounts are whole numbers; XP is in milli-points (`xp_milli`).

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

### Economy behaviour operators should know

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

## People and owners API

Every user owns a namespace (a project with `kind = 'user'`, slug = lowercase username);
teams are projects with `kind = 'team'`. Both share the first URL segment, in the web app
(`/<owner>/<repo>/…`, `/<owner>/-/quests`) and in git URLs, so a new user or team can't take
an existing name (409 `taken`) or a reserved word (`admin`, `api`, `search`, `settings`, …;
see `slug::RESERVED`). Old `/p/<slug>/r/<repo>/…` web links redirect.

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
  viewer's local day (the web app sends `to`). Migration 0010 re-indexes older UTC days.
- **Counts include private repositories** as bare numbers (like GitHub); their names only
  appear to people who may read them.
- **Existing repositories stay private** after the upgrade; the web form defaults new ones to
  public.

## Checks

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && npx vitest run && npx tsc -b)
```

The server tests open many databases in parallel. On a PostgreSQL with the default
`max_connections = 100` and other clients connected (such as a running dev server), a test can
occasionally fail with `PoolTimedOut`. Stop other clients, raise `max_connections`, or run
`cargo test -- --test-threads 4`.

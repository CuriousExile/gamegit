# Gamegit — Design

How Gamegit is built and why. The goals are in [vision.md](vision.md), and the rules for
players are in the user guides. Parts that don't exist yet are marked *(planned)*.

## Constraints

| Constraint | Consequence |
|---|---|
| Backend Rust, frontend TypeScript + React | Cargo workspace + Vite app |
| Fully offline / internal network | No CDNs, all fonts and assets bundled, vendorable dependencies, no telemetry, no external AI |
| No Docker | CI runs jobs as native processes |
| Enterprise environment | Org chart, permission model, audit trail, directory login *(planned)* |
| Deterministic scoring, no overrides | Versioned scorer, stored breakdowns, exact rollback on revert |
| Dark theme only (for now) | Theme built on design tokens, so a light theme can be added later |
| Linux first, macOS supported | Server and runner build and run on both |

**Anti-goals:**
- A theme that hurts usability.
- Scores that can be farmed.
- Anything that needs the internet or a container runtime.
- Manual score overrides.

## Architecture

```
                 ┌─────────────────────── gamegit (single server binary) ───────────────────────┐
 browser ──HTTP──┤ web UI (embedded static React build)                                         │
 git client ─────┤ smart-HTTP git endpoints ──► GitBackend trait ─┬─ NativeBackend (gg-git)      │
 runner ─────────┤ runner API (planned)                           └─ GitBinaryBackend (git CLI)  │
                 │ REST/JSON API (/api/v1) ──► domain services ──► Store (PostgreSQL)           │
                 │ background workers: scoring, monthly gold allowance                          │
                 └──────────────────────────────────────────────────────────────────────────────┘
```

| Crate | Role |
|---|---|
| `gg-git` | Native git: objects, loose and pack storage, deltas, refs, tree diff, three-way merge, smart protocol |
| `gg-gitcli` | `GitBackend` implementation that delegates to the `git` binary |
| `gg-backend` | The `GitBackend` trait and shared types, so the server doesn't depend on a backend |
| `gg-score` | Scoring engine: a pure library with no I/O beyond its inputs |
| `gg-store` | PostgreSQL persistence (sqlx with runtime-checked queries, embedded migrations) |
| `gg-server` | axum HTTP server, auth, API and workers; builds the `gamegit` binary |
| `gg-ci`, `gg-runner` | *(planned)* CI file evaluator and runner binary |

The frontend lives in `web/` (Vite + React + TypeScript) and is embedded into the server binary.
A deployment is one binary, a data directory, a config file and PostgreSQL. Ledger and score
writes use transactions with row locks wherever balances are touched. Repositories are bare
repositories at `data/repos/<id>.git`, with the same layout in both git modes.

## Git

**Two modes, one contract.**
- **Native** (default): everything runs in `gg-git`, and no `git` binary is needed.
- **Git binary:** the server shells out to `git` (`upload-pack`/`receive-pack --stateless-rpc`,
  `cat-file --batch`, `merge-tree --write-tree`, …).

Both implement `GitBackend` and run the same conformance suite, which drives the real `git`
client against each backend. Any divergence is a bug.

**Native scope:**
- **Objects:** SHA-1 objects (the hash type is abstracted for SHA-256 later), loose objects,
  pack v2 with OFS/REF deltas, and packed-refs.
- **Writes:** incoming packs (thin-pack completion included) and ref updates with
  compare-and-swap and lock files.
- **Fetch:** deltified pack generation, protocol v2 (`ls-refs`, `fetch`, shallow) with v0 as a
  fallback.
- **Push:** receive-pack with `report-status`, `side-band-64k`, `delete-refs`, `atomic` and
  `ofs-delta`.
- **Merges:** tree diff and a three-way merge (tree level plus diff3 content merge) for
  server-side merges.
- **Maintenance:** repacking.
- *(planned)* SSH transport, `--deepen`, `--shallow-since`.

The server enforces permissions before it updates any ref. After a push it updates merge
requests, scoring and commit activity.

## Scoring engine (`gg-score`)

This is the core of the product. `score(input) -> ScoreReport`:
- **Input:** the base tree, the head tree (the MR's merge base up to its head), file contents
  and the scoring history of the touched files.
- **Guarantees:** pure, deterministic and versioned (`SCORER_VERSION`).
- **Output:** a total plus a line-item breakdown with reasons. It is stored with the MR and
  never edited.

Pipeline (each stage is replaceable):
1. **Normalize:** tree-sitter parses both sides, comments and trivia are dropped, and the
   result is a normalized tree. Identical trees mean a formatting-only change, which scores 0.
2. **Extract units:** functions, methods, types, impls, top-level statements, CSS rules and
   HTML elements.
3. **Fingerprint:** an exact hash plus a rename-insensitive *shape* hash.
4. **Match** old and new units: by qualified name, then by shape (finds moves and renames),
   then by similarity.
5. **Classify** each change as added, removed, moved/renamed-only, refactor,
   behaviour-change or duplicate.
6. **Measure functionality, not code complexity:**
   - new outcomes
   - new public surface
   - new integrations
   - new data
   - plain statements
7. **Value:** apply multipliers (refactor, tests, HTML/CSS, duplicates, removals), then a
   concave curve per file. The curve includes the last 14 days of history on the same file,
   so splitting work across MRs earns nothing extra.
8. **Reach:** behaviour changes across several modules earn a capped bonus.

**Languages:** full analysis for Rust, Go, JavaScript, TypeScript/TSX, HTML and CSS. Other
text files get a capped line count. Docs, lockfiles, generated files and data files score 0.

**Constants:** all of them live in a versioned `ScoringProfile`. Changing one bumps the
version, and old MRs are never rescored.

**Reverts:** a merged MR recognised as a revert reverses the original's XP and gold exactly,
using the stored breakdown.

**Quality bar:** a golden corpus per language covers formatting, comment, rename, move,
refactor, small and large feature, copy-paste, test-only, and clean vs. convoluted twins. The
twins must score within 30 % of each other, and formatting must score exactly 0. Player-facing
rules and numbers are in [scoring.md](scoring.md).

## Game layer

- **XP:** from the score of every merged MR. It can't be spent and drives levels and
  per-repository leaderboards. Approving reviewers get 10 %.
- **Gold:** only from quest bounties, and spent in the shop.
- **Allowances:**
  - Every month each manager receives `N × direct reports` gold.
  - Budgets are capped at 3 months of income.
  - The reviewer share is fixed on each quest when it is created.
- **Ledger:** a double-entry ledger with these accounts:
  - manager budget
  - quest escrow
  - wallet
  - shop escrow
  - mint

  Every movement is immutable and exactly reversible.
- **Quests:**
  - A quest is an issue with an optional bounty and a single assignee.
  - "Closes #n" in a merge request links it.
  - Merging pays the developer and the approving reviewers.
  - Cancelling a quest refunds its funders.
  - A revert takes everything back, even if a wallet goes negative.
- **Org chart:** set by admins *(LDAP/AD import planned; manual choices survive sync)*.
- **Shop:** admins stock it. Purchases sit in escrow until an admin hands the item over or
  refunds it.

Details are in [quests.md](quests.md) and [economy.md](economy.md).

## Platform

- **Owners:**
  - Every user has a personal namespace, and teams are shared namespaces.
  - Both use the first URL segment.
  - Repositories are private or public.
- **Permissions:**
  - Site admin.
  - Per owner: owner, maintainer, developer, reporter, guest.
  - Managers are an org concept. They fund quests where they are at least reporter.
- **Code and review:**
  - Code: file browser, commits, compare.
  - Merge requests within one repository, with threads, inline comments, suggestions,
    approvals tied to a head, and merge commit, squash or fast-forward merges.
  - *(planned)* blame, protected branches, forks.
- **Auth:**
  - Local accounts (argon2id), sessions with CSRF protection, and personal access tokens.
  - *(planned)* LDAP/AD, OIDC and an audit log UI.
- **People:** dashboard, profiles with avatars and a commit calendar, and global search. See
  [people.md](people.md).

## CI *(planned)*

- **`.gamegit-ci.yml`:** a subset close to GitLab CI, covering stages, rules, needs,
  artifacts, caches, `extends`, `include: local` and YAML anchors. `image` and `services` are
  ignored with a warning.
- **`gamegit-runner`:** long-polls the server for jobs. Its executors are `user` (each job
  runs as a low-privilege user in a fresh workspace) and `shell`.
- **Offline:** caches and artifacts are stored on the server, so builds work without internet.
- **Merge gating:** merges can require a passing pipeline, which gates XP and gold.

## UI ("Guild Hall")

- **Procedural pixel art:** a dark fantasy guild hall. Wood, parchment, stone, brass, iron and
  leather are generated in the browser from a seed per element (`web/src/forge`). Each art
  pixel is 3 CSS pixels and shaded with ordered dithering. No tiles repeat and nothing is
  downloaded. Bitmaps are cached by seed, size and type.
- **Themed controls:** iron fittings, hard pixel shadows and pixel-sprite icons. Scrollbars,
  selects and tooltips are all themed.
- **Rejected styles:** CSS gradients, tiled or repeating backgrounds, flat single-colour
  buttons and menus, small icons, blurred text shadows.
- **Usability first:**
  - Code and diff views get most of the screen.
  - Text contrast is high (no red-on-brown). Decoration goes on frames, chrome and controls,
    never inside the content people work with.
  - Everything works from the keyboard.
  - A *plain mode* setting makes code views fully plain.
- **Offline fonts:** bundled and open-licensed.

## Operations

- **Config:** `gamegit.toml` (see `gamegit.example.toml`).
- **Backup:** a PostgreSQL dump plus the data directory.
- **Setup and commands:** see [dev.md](dev.md).

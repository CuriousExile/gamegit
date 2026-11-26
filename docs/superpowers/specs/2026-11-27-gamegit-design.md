# Gamegit — Design

Date: 2026-11-27 · Status: approved direction (user delegated remaining decisions)

Items marked **[call]** were decided by Claude after the user said "I fully trust you, continue". Everything else was stated or confirmed by the user.

---

## 1. Intent

A self-hosted git platform (repositories, merge requests, code review, issues, CI) whose users are *players*: issues are **quests** with gold bounties, merged work earns **XP**, gold buys items in an admin-stocked **shop**.

Why: (a) the user wants to use it with real teams in an enterprise setting; (b) it is a probe of how far AI-built software can go. Therefore: production quality, taken as far as possible.

The **core** is not the gamification itself but:
1. A **deterministic scoring engine** rating each merge request by how much functionality it adds, ignoring formatting/comments/docs.
2. A **git network protocol implementation** (with a second mode that delegates to the `git` binary).

### Success
- Teams can host code, review MRs, run CI and track issues without any other tool.
- Scores are explainable line-by-line, reproducible, and reformatting earns exactly 0.
- Runs completely inside an internal network with no internet access, without Docker.

### Anti-goals (failure even if it "works")
- Theme hurts usability: code/diff/review areas must be large, fast and readable; text contrast high. A setting makes code views fully plain.
- Scores that can be farmed (reformatting, comment spam, copy-paste, convoluted code, splitting work into many MRs).
- Anything that requires internet at runtime or a container runtime.
- Manual score overrides (explicitly not wanted).

## 2. Hard constraints

| Constraint | Consequence |
|---|---|
| Backend Rust, frontend TypeScript + React | Cargo workspace + Vite app |
| No Docker / no images for CI | Native process runner |
| Fully offline / internal network | No CDNs, all fonts/assets bundled, deps vendorable, no telemetry, no external AI |
| Enterprise environment | Org chart, LDAP/AD + OIDC login, audit log, permission model |
| Deterministic scoring, no overrides | Versioned scorer, stored breakdowns, exact rollback on revert |
| Dark mode only (for now) | Single theme, but tokens structured so a light theme could come later |
| Linux first, macOS supported | Server and runner build and run on both |

## 3. Architecture overview

```
                 ┌─────────────────────── gamegit (single server binary) ───────────────────────┐
 browser ──HTTP──┤ web UI (embedded static React build)                                         │
 git client ─────┤ smart-HTTP git endpoints ──► GitBackend trait ─┬─ NativeBackend (gg-git)      │
 runner ─────────┤ runner API (long-poll jobs, logs, artifacts)   └─ GitBinaryBackend (git CLI)  │
                 │ REST/JSON API ──► domain services ──► Store (PostgreSQL)               │
                 │ background workers: scoring, CI scheduler, monthly gold allowance, LDAP sync  │
                 └──────────────────────────────────────────────────────────────────────────────┘
 gamegit-runner (separate binary, on build machines): polls server, runs jobs as low-priv user
```

### Cargo workspace **[call]**

| Crate | Role |
|---|---|
| `gg-git` | Native git: objects, loose + pack storage, pack index, deltas, refs, tree diff, three-way merge, smart protocol (upload-pack v2 + v0, receive-pack) |
| `gg-gitcli` | `GitBackend` implementation delegating to the `git` binary |
| `gg-backend` | `GitBackend` trait + shared types (so server code is backend-agnostic) |
| `gg-score` | Scoring engine (pure library, no I/O besides inputs given to it) |
| `gg-ci` | `.gamegit-ci.yml` parser/evaluator (GitLab-CI-compatible subset), pipeline planner |
| `gg-runner` | Runner binary |
| `gg-store` | Persistence (sqlx + PostgreSQL, migrations) |
| `gg-server` | axum HTTP server, auth, API, workers; binary `gamegit` |

Frontend: `web/` (Vite + React + TypeScript). Built assets are embedded into the server binary (rust-embed) so a deployment is one binary + data dir + config file.

### Storage (user decision)
**PostgreSQL** via sqlx (runtime-checked queries, so builds need no database) with embedded migrations. Ledger and score writes use transactions with `SERIALIZABLE`/row locks where balances are touched. Dev/test: local PostgreSQL; integration tests create an isolated database per test. Git repositories live as bare repos on disk (`data/repos/<id>.git`), identical layout in both git modes so a deployment can switch modes.

## 4. Git

### 4.1 Two modes
- **Native** (default): everything in `gg-git`, no git binary on the server.
- **Git binary**: `gg-gitcli` shells out to `git` (`upload-pack --stateless-rpc`, `receive-pack --stateless-rpc`, `cat-file --batch`, `merge-tree --write-tree`, `diff-tree`, `update-ref --stdin`).
- Both implement `GitBackend` and run the **same conformance test suite**; tests use the real `git` client against each backend (clone, fetch incremental, push new branch, force-push, delete branch, tags, shallow clone, large binary file, concurrent pushes). Divergence = bug.

### 4.2 Native scope
- Object format: SHA-1 repositories (SHA-256 later, abstracted hash type).
- Read: loose objects, packfiles (v2 index), OFS/REF deltas, packed-refs.
- Write: loose objects, incoming packs (index-pack equivalent incl. delta resolution, thin-pack completion), ref updates with compare-and-swap + lock files.
- Pack generation for fetch: object enumeration from wants/haves, delta compression (sliding window on similar objects) **[call: first version may send undeltified packs; deltas added in the same milestone before release]**.
- Protocol: smart HTTP; protocol v2 for fetch (`ls-refs`, `fetch` with negotiation, `shallow`/`deepen`), v0 fallback; receive-pack v0/v1 with `report-status`, `side-band-64k`, `delete-refs`, `atomic`, `ofs-delta`. SSH transport is a later milestone **[call]**.
- Tree diff, rename detection (similarity), and three-way merge (tree-level + diff3 content merge) for server-side merges.
- Maintenance: `gc`-equivalent repacking job.

### 4.3 Server-side hooks
Both modes report ref updates to the server after a push: triggers MR updates, pipelines, scoring. Pre-receive policy (protected branches, permissions) is enforced by the server before refs are updated.

## 5. Scoring engine (`gg-score`) — the core

### 5.1 Contract
`score(input) -> ScoreReport` where `input` = base tree, head tree (merge-base..head of the MR), file contents, repository language config, and the **scoring history** of touched units (for anti-splitting). Pure, deterministic, versioned (`scorer_version`). The report contains the total and a line-item breakdown with reasons ("+12 new branch handling in `auth.rs::login`"). Stored with the MR; never manually changed.

### 5.2 File classification
- **Full analysis** (tree-sitter): Rust, Go, JavaScript, TypeScript/TSX (weight 1.0); HTML, CSS (weight 0.5).
- **Zero**: Markdown/docs/text, comments anywhere, whitespace/formatting, lockfiles, generated files (`Code generated … DO NOT EDIT`, `*.min.js`, `vendor/`, `node_modules/`, configured globs), binary files.
- **Tests**: test files/paths and test units (`#[test]`, `#[cfg(test)]`, `_test.go`, `*.test.ts`, `*.spec.ts`, `__tests__/`) → weight 0.15.
- **Fallback** (other languages): non-blank, non-comment line delta with a heuristic comment stripper, weight 0.2, capped per file.

### 5.3 Pipeline (each stage is a trait → replaceable later, e.g. by an AI assessor)
1. **Normalize**: parse old/new with tree-sitter; drop comments and trivia; produce a normalized AST. Identical normalized ASTs ⇒ formatting-only ⇒ 0.
2. **Extract units**: functions, methods, closures assigned to names, types/structs/enums/interfaces/classes, trait impls, top-level statements, CSS rules, HTML elements/components.
3. **Fingerprint**: exact hash + *rename-insensitive* hash (local identifiers alpha-renamed, literals bucketed).
4. **Match** old↔new units: by qualified name + kind, then by fingerprint (detects moves/renames), then by similarity.
5. **Classify** each unit change: `added`, `removed`, `moved/renamed-only`, `refactor` (external interface + behaviour features unchanged, internals changed), `behaviour-change`, `duplicate` (added unit equal to an existing unit's fingerprint = copy-paste).
6. **Measure functionality, not code complexity** — features counted on the AST *diff* (simplified GumTree-style edit script):
   - new distinct outcomes: new branches/arms/early returns/error paths leading to different results
   - new public surface: exported/pub functions, endpoints, types, fields, enum variants
   - new integration: new call edges to other modules/packages, new external APIs used
   - new data handling: new struct fields / parameters actually used
   - cross-module reach of the change
7. **Value**: per-unit points are *concave* in the measured features (diminishing returns), so verbose/convoluted code does not pay. Multipliers: refactor ×0.4, moved/renamed ×0, duplicate ×0.1, tests ×0.15, HTML/CSS ×0.5, removal small fixed credit (deleting dead code is useful, but not a feature).
8. **Anti-splitting**: the concave function is applied to a unit's *cumulative* points across MRs within a rolling window (default 14 days), using stored history ⇒ splitting work across MRs earns no more than one MR.
9. **Reach multiplier**: 1 + 0.1 per additional module with behavioural change, capped at 1.5.

All constants live in a versioned `ScoringProfile`; changing them bumps `scorer_version`. Old MRs keep their stored score (no silent rescoring).

### 5.4 Reverts
A merged MR detected as a revert (git revert of the merge, or an MR whose changes restore the pre-merge state of the reverted units) produces **reversal ledger entries**: XP and gold of the original MR (author and reviewer share) are reversed exactly, because the original breakdown is stored.

### 5.5 Quality bar
Golden test corpus per language: formatting-only diffs, comment-only, rename-only, move-only, refactor, small feature, large feature, copy-paste, test-only, convoluted-vs-clean implementations of the same feature (must score ≈ equal). Formatting-only must be exactly 0.

## 6. Game layer

### 6.1 Two currencies **[call, confirmed shape]**
- **XP**: from the score of every merged MR (quest or not). Not spendable. Levels + per-repository leaderboards (all-time, last 30 days). Reviewers who approve an MR receive review XP = 10% of its score **[call]**.
- **Gold**: only from quest bounties. Spendable in the shop.

### 6.2 Gold economy (user-defined)
- Monthly allowance for each manager: `N × direct reports` (N configurable, default 1000). Only **direct** reports count **[call]**.
- Rollover cap: balance cannot exceed 3 × the manager's monthly income.
- Managers put gold on quests; amount reflects priority.
- Reviewer share: default 10%, configurable per project, **snapshotted on the quest at creation**.
- On merge of the MR resolving the quest: escrow → developer (1 − share) and approving reviewer(s) (share, split equally if several) **[call]**.
- Earned gold never expires. Revert reclaims; balance may go negative and blocks shop purchases until positive **[call]**.
- Cancelled/unclaimed quests return escrow to the manager (ignoring the cap) **[call]**.
- "Unlimited gold" admin switch exists, low priority.
- Implementation: double-entry ledger (accounts: manager budget, quest escrow, user wallet, shop escrow), every movement an immutable entry ⇒ auditable and exactly reversible.

### 6.3 Quests
Issue + optional bounty. A developer claims a quest (single assignee **[call]**), links an MR ("Closes #12"); merge resolves the quest and pays out. Manager can unassign stale claims.

### 6.4 Org chart
Users have a manager. Imported from LDAP/AD (`manager` attribute); admin manual overrides take precedence and survive sync. Visualised as "guilds".

### 6.5 Shop
Admins create items (name, description, pixel icon, price, optional stock, optional per-user limit). Purchase moves gold to shop escrow; an admin marks it fulfilled (or refunds). Examples: merch, vacation day.

## 7. Platform features

- **Repositories**: create/import, branches, tags, protected branches, file browser, blame, commits, compare.
- **Merge requests**: source/target branch in the same repo (forks later **[call]**), diff (unified/split), inline comments, threads, suggestions, approvals (required approvals per project, author cannot approve own), pipeline must pass, merge methods: merge commit / squash / fast-forward. The score breakdown is shown in the MR.
- **Issues/quests**: labels, milestones, assignee, bounty, board view.
- **Permissions** (GitLab-like): site admin; per project: owner, maintainer, developer, reporter, guest. Managers are an org concept; they can post bounties in projects where they are at least reporter **[call]**.
- **Auth**: local accounts (argon2id), LDAP/AD bind + sync, OIDC SSO; personal access tokens for git-over-HTTP and API; sessions with CSRF protection.
- **Audit log** for admin, permission, economy and score events.

## 8. CI

- File: `.gamegit-ci.yml`, kept close to **GitLab CI**: `stages`, `default`, `variables`, `workflow:rules`, jobs with `stage`, `script`, `before_script`, `after_script`, `tags`, `rules` (`if`, `changes`, `when`), `only/except` (basic), `needs`, `dependencies`, `artifacts` (`paths`, `expire_in`, `when`, `reports:junit`), `cache` (`key`, `paths`, `policy`), `when` (`on_success`, `on_failure`, `always`, `manual`), `allow_failure`, `timeout`, `retry`, `parallel` (count), `include: local`, `extends`, YAML anchors. `image`/`services` are accepted and **ignored with a warning**. Predefined `CI_*` variables mirror GitLab names.
- **Runner** (`gamegit-runner`, Linux + macOS): registers with a token, long-polls for jobs, advertises tags (e.g. `linux`, `rust`, `node`). Executors:
  - `user` (default for production): runner starts as root and runs each job as a configured low-privilege user in a fresh temp workspace, deleted afterwards.
  - `shell`: runs as the runner's own user (dev / laptop mode).
  - Strict Linux sandbox (namespaces/landlock, no network) = later option.
- Job flow: fetch repo via job token, run scripts with process-group kill on timeout/cancel, stream logs in chunks, upload artifacts, restore/save caches (stored on the server ⇒ offline builds).
- Toolchains are installed on runner hosts; nothing is downloaded by the platform.
- MRs require a passing pipeline to merge (configurable), which gates XP and gold.

## 9. UI / design system ("Guild Hall")

Reference: `.superpowers/brainstorm/*/content/guild-hall-pixel-v3.html` (approved).

- Dark fantasy guild hall, **procedural pixel art**: every surface (wood, parchment, stone, brass, iron, wax, cloth, leather) is generated in the browser from a seed (stable per element, e.g. derived from entity id), at 3 CSS px per art pixel, with ordered dithering. No repeating tiles, no image downloads.
- Iron corner fittings, hard pixel drop shadows, crisp 1-px text outlines (no offset blur shadows), pixel-sprite icons (large, dark outline), pixel sword cursor, themed scrollbars, right-click menus (scroll), tooltips (hanging signs), ribbons, vials.
- Texture engine is a TS module with caching (seed + size + type ⇒ bitmap), generated off the main thread where large (OffscreenCanvas in a worker) **[call]**.
- **Usability rules**: code/diff/review views get the dominant screen area; code surfaces are clean (lightly framed) with a "plain mode" setting; high text contrast (no red-on-brown); everything keyboard-accessible; native context menu available with Shift+right-click **[call]**.
- Fonts bundled with the app (open-licensed); no external requests.

## 10. Operations

- Config: `gamegit.toml` (listen address, data dir, git mode, auth providers, economy constants, scoring profile).
- One server binary with embedded UI, one runner binary. Systemd/launchd examples.
- Offline builds: `cargo vendor` + vendored npm packages supported; CI of this repo itself can run on its own runner.
- Backup = PostgreSQL dump + data dir (repos, artifacts, caches).

## 11. Roadmap (milestones; each gets its own implementation plan)

1. **Foundation**: workspace, config, store + migrations, local auth/sessions/tokens, users/projects/repos CRUD, `GitBackend` trait, git-binary backend, smart-HTTP clone/push working end-to-end, web shell with design-system core (texture engine, frames, buttons, icons).
2. **Scoring engine**: `gg-score` complete for the six languages with golden corpus.
3. **Native git**: `gg-git` storage + protocol + merge, passing the shared conformance suite.
4. **Code & review**: file browser, commits, diffs, MRs, comments, approvals, merges, score display.
5. **Quests & economy**: issues/quests, ledger, allowances, payouts, reverts, shop, XP/levels/leaderboards, org chart.
6. **CI**: YAML, scheduler, runner, logs, artifacts, caches, MR gating.
7. **Enterprise**: LDAP/AD, OIDC, audit log UI, admin console, protected branches polish.
8. **Hardening**: performance, repacking, backups, docs, packaging.

## 12. Left to the builder
Exact UI layouts per page (following §9), API shape (REST/JSON under `/api/v1`), exact scoring constants (tuned against the golden corpus), migration details, pack delta heuristics.

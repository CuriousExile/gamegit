# M6 People & Navigation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Gamegit feel like a modern forge around people: GitHub-style owners (`/arne/quests`), private repos, a personal dashboard with a commit calendar, editable profiles with avatars, clickable names everywhere, a general search, a sidebar layout, syntax highlighting, a sans-serif font and custom dropdowns.

**Architecture:** Every user gets a *personal namespace* — a `projects` row with `kind = 'user'` and `owner_user_id`, whose slug is the username — so quests, gold, MRs and permissions keep working unchanged. Team projects (`kind = 'team'`) stay and are called "Teams" in the UI. Usernames and project slugs share one namespace, so the web app routes `/:owner/:repo/...` (matching the existing git URL `/{owner}/{repo}.git`). Repositories get `visibility` (`private` | `public`); public repos are readable (Guest) by every signed-in user, in the API and over git. Commit activity is indexed per push into a `contributions` table (author email → user) with a startup backfill.

**Tech Stack:** Rust (axum, sqlx/PostgreSQL), React 19 + TanStack Query + react-router, vitest; new npm deps `@fontsource-variable/inter` and `highlight.js` (both bundled, offline).

**Spec:** `docs/superpowers/specs/2026-11-27-gamegit-design.md` (§7 platform, §9 UI) plus the user's 2026-11-30 request list (this plan's Goal). SSH keys are explicitly out of scope (user decision).

## Global Constraints

- Fully offline: fonts and highlighters are bundled npm packages, no CDN, no external requests.
- Dark only; usability over theme; high text contrast (no red-on-brown); code areas stay large; plain-mode toggle keeps working.
- Everything keyboard-accessible; animations respect `prefers-reduced-motion`.
- The user's email is private: profiles and search never return emails.
- No SSH in this milestone.
- Conventional Commits with explanatory bodies, trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Decisions (made on the user's behalf; ledgered)

- D1 Personal namespace = `projects` row (`kind='user'`), not a new owner table — reuses every per-project feature.
- D2 Migration creates one personal namespace per existing user; if a team project already uses the username as slug, the personal slug becomes `<username>-<id>`.
- D3 Shared namespace: creating a user or project fails with 409 `taken` when the name is used by the other kind; reserved names (`api, assets, login, logout, admin, shop, purse, tokens, guilds, teams, search, settings, new, u, p, explore, dashboard, quests, help`) are rejected for both.
- D4 Existing repos stay `private` (today's behavior). New-repo form defaults to `public`.
- D5 Public repo → non-members get Guest on that repo only (code, commits, MRs read, git fetch). Quests and project settings stay member-only.
- D6 Contribution counts count every indexed commit (private ones too, as bare numbers, like GitHub); repo names are only listed when the viewer can read the repo.
- D7 Commit → user by case-insensitive author email; only commits reachable from branch updates are indexed; ≤ 5000 commits per push; backfill walks each repo's default branch once.
- D8 Avatars: PNG/JPEG/WebP/GIF up to 512 KiB, magic-byte checked, stored in Postgres; default is a procedural pixel avatar seeded by username.
- D9 Search covers users, owners (teams + people), repos the viewer can read, quests and MRs in projects the viewer can read; case-insensitive substring, ≤ 8 per kind.
- D10 Old `/p/<slug>/r/<name>/…` links redirect to `/<slug>/<name>/…`.
- D11 Font: Inter (variable, bundled). Monospace stays the system mono stack.
- D12 Highlighting: highlight.js core + registered languages; highlighted per file then split into lines keeping open spans. Diff view not highlighted this milestone.

## Review Focus

- A non-member requesting a private repo by URL (web API, git, search, profile, calendar) must get 404 / no listing.
- Renaming collisions: a username equal to a team slug, a reserved word, uppercase usernames (`Arne` vs `arne`).
- Highlighting of multi-line tokens (block comments, raw strings) must keep line numbers aligned and never inject unescaped HTML from file content.
- Custom Select must work by keyboard only (open with Enter/Space/ArrowDown, move, Escape closes without change, Enter selects) and announce via listbox/option roles.
- Avatar upload of a non-image or oversize file → 400 with a readable message; serving sets the stored content type and `X-Content-Type-Options: nosniff`.

---

### Task 1: Look & feel basics

**Files:** `web/package.json`, `web/src/main.tsx`, `web/src/ui/theme.css`, `web/src/App.tsx`, `web/src/ui/ui.test.tsx`, Tokens styles.

- [ ] Test: logo is a link to `/` named "Gamegit home"; RED, then make `.logo` a `<Link to="/" aria-label="Gamegit home">` with a hover/focus animation (sword swings 20°, text glows; none under `prefers-reduced-motion`).
- [ ] Add `@fontsource-variable/inter`, import in `main.tsx`; `--sans: 'Inter Variable', system-ui, sans-serif`; replace every `var(--serif)` and serif use with `--sans`.
- [ ] Fix the "Forge token" button hover shadow (inspect live; the shadow must move with the button).
- [ ] `npm test`, `npm run build`, commit `feat(web): sans-serif type, clickable animated logo, token button fix`.

### Task 2: Custom Select

**Files:** Create `web/src/ui/Select.tsx`, `web/src/ui/select.test.tsx`; replace every native `<select>` (`grep -rn "<select" web/src`).

**Produces:** `Select<T extends string>({ label, value, options: {value: T; label: string}[], onChange(v: T), disabled?, className? })`.

- [ ] Tests: renders a button with `aria-haspopup="listbox"` showing the current label; ArrowDown opens, ArrowDown/Enter picks the next option and calls onChange; Escape closes without onChange; click outside closes; the open list has `role="listbox"` with `aria-selected` on the current option. RED → implement → GREEN.
- [ ] Replace native selects (branch switcher, assignee, milestone, manager, role, …); existing page tests updated to the new interaction.
- [ ] Commit `feat(web): themed keyboard-accessible Select replaces native dropdowns`.

### Task 3: Syntax highlighting

**Files:** Create `web/src/ui/highlight.ts`, `web/src/ui/highlight.test.ts`; modify `web/src/ui/CodeView.tsx`, `web/src/pages/RepoCode.tsx`, `theme.css`.

**Produces:** `languageFor(path: string): string | null`; `highlightLines(text: string, lang: string | null): string[]` (one safe HTML string per line).

- [ ] Tests: `languageFor('src/main.rs') === 'rust'`, `.tsx → typescript`, `Makefile`/unknown → null; `highlightLines('fn main() {}', 'rust')[0]` contains `hljs-keyword`; a block comment spanning 3 lines yields 3 lines each wrapped in the comment span; `<script>` in text is escaped; null lang returns escaped plain lines.
- [ ] CodeView takes `path` and renders highlighted lines (plain mode keeps colors, only drops the frame). Token colors high-contrast on the code background.
- [ ] Commit `feat(web): syntax highlighting in the file view`.

### Task 4: Owners, visibility and shared namespace (server)

**Files:** Create `crates/gg-store/migrations/0008_people.sql`; modify `crates/gg-store/src/{lib.rs,projects.rs,users.rs,repos.rs}`, `crates/gg-server/src/{slug.rs,code.rs,git_http.rs}`, `api/{mod.rs,projects.rs,repos.rs,admin.rs}`; tests `crates/gg-server/tests/owners_api.rs`.

**Produces:**
- SQL: `projects.kind TEXT NOT NULL DEFAULT 'team' CHECK (kind IN ('team','user'))`, `projects.owner_user_id BIGINT UNIQUE NULL REFERENCES users ON DELETE CASCADE`; `repositories.visibility TEXT NOT NULL DEFAULT 'private' CHECK (visibility IN ('private','public'))`, `repositories.description TEXT NOT NULL DEFAULT ''`; `users.bio TEXT NOT NULL DEFAULT ''`; `avatars(user_id PK, content_type, bytes BYTEA, updated_at)`; backfill personal namespaces (D2) with owner membership.
- Store: `Store::personal_project(user_id) -> Result<Project>` (create-if-missing, used by user creation), `Store::name_taken(name) -> Result<bool>` (users ∪ projects, case-insensitive), `Store::readable_repos(viewer_id, is_admin, owner_project_id: Option<i64>) -> Result<Vec<(Project, Repository)>>`, `Store::set_repo_visibility(repo_id, &str)`.
- Server: `slug::validate_owner(name)` (D3 reserved list), `repo_ctx` grants Guest on public repos to non-members; git fetch same; `GET /api/owners/{name}` → `{kind, slug, name, description, user?: UserRef, repos: RepoDto[]}` (only readable repos); `RepoDto` gains `owner`, `visibility`, `description`; `POST /projects/{slug}/repos` accepts `visibility`, `description`; `PATCH /projects/{slug}/repos/{name}` (Maintainer) sets them; `GET /api/repos` → readable repos for the sidebar/dashboard; `ProjectDto` gains `kind`; `GET /projects` lists teams only.
- [ ] Tests (RED first): new user gets namespace `/api/owners/<username>` with kind `user`; user creation with a team slug → 409; reserved `shop` → 400; outsider reading a private repo → 404 and a public one → 200 (tree) but 403 on create MR? (no: Guest cannot open MRs → 403); outsider git info/refs on public repo → 200, private → 404; `/api/repos` excludes others' private repos; owner can create a repo in own namespace with visibility private.
- [ ] Implement; full `cargo test --workspace`; commit `feat(server): personal namespaces, repo visibility, shared owner names`.

### Task 5: Contributions index (server)

**Files:** migration `0008_people.sql` (same file: `contributions(repo_id, oid, user_id NULL, author_email, day DATE, PRIMARY KEY(repo_id, oid))`, `repositories.activity_indexed BOOLEAN DEFAULT false`); create `crates/gg-store/src/activity.rs`, `crates/gg-server/src/game/activity.rs`; hook in `mr/mod.rs::on_push` and the startup worker; tests `crates/gg-server/tests/activity_api.rs`.

**Produces:** `Store::record_commits(repo_id, &[(oid, email, day)])` (ON CONFLICT DO NOTHING, user resolved by lower(email)); `Store::contribution_days(user_id, from: NaiveDate, to: NaiveDate) -> Vec<(NaiveDate, i64)>`; `Store::contributed_repos(user_id, viewer_id, is_admin)`; `game::activity::index_push(st, ctx, updates)`; `game::activity::backfill(st)`; `GET /api/users/{u}/contributions?to=YYYY-MM-DD` → `{from, to, total, days: [{day, count}]}` covering 53 weeks ending `to` (default today).
- [ ] Tests: push of 3 commits by a user's email → 3 counted on their author days; unknown email ignored for users; re-push idempotent; backfill indexes an existing repo once; private repo of another project still counts (D6) but `contributed_repos` for an outsider viewer hides it.
- [ ] Commit `feat(server): commit activity index for contribution calendars`.

### Task 6: Profiles, avatars, search (server)

**Files:** `api/people.rs`, create `api/search.rs`, `api/mod.rs`; tests `crates/gg-server/tests/profile_search_api.rs`.

**Produces:** `PATCH /api/me {display_name?, bio?}`; `PUT /api/me/avatar` (raw body, Content-Type image/*), `DELETE /api/me/avatar`; `GET /api/users/{u}/avatar` (404 when none; `Cache-Control: no-cache`, nosniff); profile gains `bio`, `has_avatar`, `repos` (owned, readable), `contributed` (readable); `UserRef` gains `has_avatar`; `GET /api/search?q=` → `{users, owners, repos, quests, mrs}` (D9; `q` 1–100 chars).
- [ ] Tests: avatar round trip and content type; text/plain → 400; 600 KiB → 413/400; display name blank → 400; search finds a public repo of another user, not a private one; quests only from member projects; users result has no email.
- [ ] Commit `feat(server): editable profiles, avatars and global search`.

### Task 7: Shell — header search, sidebar, owner routes (web)

**Files:** `App.tsx`, create `web/src/ui/{Sidebar.tsx,SearchBox.tsx,Avatar.tsx,UserLink.tsx}`, `web/src/paths.ts`; update `RepoHeader.tsx` (`repoHref` → `/${owner}/${repo}/…`), all pages building `/p/…` links; create `pages/{Owner.tsx,Search.tsx,NewRepo.tsx,Teams.tsx}`; tests `web/src/pages/shell.test.tsx`.

**Produces:** routes `/` (Dashboard, Task 8), `/teams`, `/search?q=`, `/new`, `/:owner`, `/:owner/:repo` (+ `tree|blob|commits|commit/:oid|compare|mrs…|leaderboard|settings`), `/:owner/-/quests…`, `/:owner/-/settings`; `/p/*` redirects (D10). Header: logo, SearchBox (debounced 200 ms, results grouped, arrow keys, Enter opens `/search`), stats, avatar menu (Profile, Settings, Leave). Sidebar: main nav (Dashboard, Teams, Guilds, Quests? no — Shop, Purse, Tokens, Admin) and, inside a repo, a "Repository" section replacing the repo tab bar. `UserLink` (avatar + display name → `/u/:username`) used wherever a person is named.
- [ ] Tests: `/p/a/r/b/tree` redirects to `/a/b/tree`; sidebar shows repo links inside a repo; search box shows grouped results from a mocked API and Enter navigates; a name in an MR page links to `/u/<username>`.
- [ ] Commit `feat(web): sidebar layout, global search and owner URLs`.

### Task 8: Dashboard and profile pages (web)

**Files:** create `web/src/ui/ContributionCalendar.tsx`, `pages/Dashboard.tsx`, `pages/Settings.tsx` (profile edit + avatar), rewrite `pages/Profile.tsx`; tests `web/src/pages/people.test.tsx`.

- [ ] Calendar tests: 53 columns × 7 rows of cells for the given range; level 0–4 by quartiles of the user's non-zero counts; each cell has an accessible label `"3 commits on 2026-11-02"`; month labels; legend "Less … More".
- [ ] Dashboard: greeting + calendar + "Your repositories" (with New) + "Contributed to" + "Your quests" (assigned, open) + Guild/XP summary. Profile: avatar, name, bio, level, calendar, repos, contributed, existing XP/guild panels. Settings: display name, bio, avatar upload/remove with preview.
- [ ] Commit `feat(web): personal dashboard with commit calendar, profile pages and settings`.

### Task 9: Docs, live check, final review

- [ ] `docs/dev.md` API table + `docs/people.md` (owners, visibility, calendar, search); live-check every page at 1440 and 1280 px; final whole-branch review; fix pass.

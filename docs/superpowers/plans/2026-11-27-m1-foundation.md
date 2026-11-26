# Milestone 1 — Foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A running `gamegit` server where an admin can log in, create projects and repositories in a themed web UI, and clone/push those repositories over smart HTTP (git-binary mode).

**Architecture:** Cargo workspace under `crates/`; axum server (`gg-server`) on PostgreSQL (`gg-store`); git access only through the `GitBackend` trait (`gg-backend`), implemented in this milestone by `gg-gitcli`. React/Vite frontend in `web/` with the procedural "Guild Hall" texture engine; built assets embedded into the server binary.

**Tech Stack:** Rust stable (1.100), tokio, axum 0.8, sqlx 0.8 (postgres, runtime queries, migrations), argon2, clap, serde/toml, rust-embed (allow_missing), thiserror, tracing; React 19, TypeScript, Vite, react-router, @tanstack/react-query, vitest.

**Spec:** `docs/superpowers/specs/2026-11-27-gamegit-design.md`

## Global Constraints

- No runtime internet access: no CDN links, fonts/assets bundled, no telemetry.
- No Docker anywhere (dev, tests, deployment).
- Database: PostgreSQL only; tests use `#[sqlx::test]` (isolated DB per test) with `DATABASE_URL` pointing at a local server.
- All git access from server code goes through `GitBackend`; nothing outside `gg-gitcli` spawns `git`.
- Repositories are stored at `<data_dir>/repos/<repo_id>.git` (id-based, never user-supplied paths).
- Slugs (project + repo names): `^[a-z0-9][a-z0-9._-]{0,62}$`, must not end in `.git`, must not contain `..`.
- UI: dark only, follows the approved mockup `.superpowers/brainstorm/*/content/guild-hall-pixel-v3.html`; crisp 1-px text outlines, no offset blur shadows; high contrast (no red text on brown/parchment); code/content areas get priority space.
- Every commit message ends with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **gzip-encoded git POST bodies** — git sends `Content-Encoding: gzip` for larger upload-pack requests; clone of a repo with many refs must work (Task 5 test `clone_with_gzip_request_body`).
2. **Path traversal / odd names** — `../x`, `foo.git`, uppercase, empty names must be rejected with 400, never touch the filesystem (Task 6 test `rejects_invalid_slugs`).
3. **Wrong or missing credentials on git push/clone** — must return 401 with `WWW-Authenticate: Basic realm="gamegit"` so git prompts, and 403 (not 404 leak beyond membership) for authenticated non-members with read but no write (Task 5 tests).
4. **Large pushes are streamed** — receive-pack input/output must not be buffered fully in memory (Task 5 test `serve_streams_large_push` pushes a 50 MB blob with a memory-independent assertion: completes and ref updated).
5. **Protocol v2 clients** — `Git-Protocol: version=2` header forwarded as `GIT_PROTOCOL`; no `# service=` preamble for v2 (Task 5 test `clone_protocol_v2`).

---

## File Structure

```
Cargo.toml                       workspace
crates/gg-backend/src/lib.rs     ObjectId, RefEntry, RefUpdate, Service, GitError, GitBackend trait, diff_refs
crates/gg-gitcli/src/lib.rs      GitCliBackend (spawns git)
crates/gg-gitcli/tests/          backend tests using real git client
crates/gg-store/migrations/      SQL migrations
crates/gg-store/src/{lib,users,sessions,tokens,projects,repos,ref_log}.rs
crates/gg-server/src/main.rs     clap CLI: serve | migrate | admin create-user
crates/gg-server/src/{config,state,error,auth,slug}.rs
crates/gg-server/src/api/{mod,session,tokens,projects,repos,admin}.rs
crates/gg-server/src/git_http.rs smart-HTTP endpoints
crates/gg-server/src/web.rs      embedded SPA serving
crates/gg-server/tests/          HTTP + git end-to-end tests
web/                             Vite app
web/src/forge/                   texture engine + sprites (pure TS, tested)
web/src/ui/                      themed components
web/src/pages/                   Login, Projects, Project, Repo, Tokens
docs/dev.md                      local setup (Rust, PostgreSQL via Homebrew, npm)
```

---

### Task 1: Workspace, config and CLI skeleton

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml` (channel `stable`), `crates/gg-server/{Cargo.toml,src/main.rs,src/config.rs}`, `gamegit.example.toml`, `docs/dev.md`
- Test: `crates/gg-server/src/config.rs` (unit tests)

**Interfaces:**
- Produces: `gg_server::config::{Config, GitMode}`, `Config::load(path: &Path) -> anyhow::Result<Config>`
  - `Config { listen: SocketAddr, public_url: String, data_dir: PathBuf, database_url: String, git_mode: GitMode, session_ttl_hours: u32 /*default 168*/, web_dir: Option<PathBuf> }`
  - `enum GitMode { GitBinary, Native }` serialized as `"git-binary"` / `"native"`.
  - Env var `GAMEGIT_DATABASE_URL` overrides `database_url`.
- CLI (clap): `gamegit serve --config <path>`, `gamegit migrate --config <path>`, `gamegit admin create-user --config <path> --username <u> --email <e> --password <p> [--admin]`.

- [ ] **Step 1: Write failing tests** `parses_example_config` (loads `gamegit.example.toml`, asserts `git_mode == GitMode::GitBinary`, `session_ttl_hours == 168`), `env_overrides_database_url`, `native_mode_parses`.
- [ ] **Step 2: Run** `cargo test -p gg-server config` → FAIL (missing module).
- [ ] **Step 3: Implement** config + clap skeleton (`serve` just logs "not yet implemented" for now). Write `docs/dev.md`: install Rust via rustup, `brew install postgresql@17 && brew services start postgresql@17`, `export DATABASE_URL=postgres://$USER@localhost/postgres`, `cd web && npm install`.
- [ ] **Step 4: Run** `cargo test -p gg-server config` → PASS; `cargo run -p gg-server -- --help` lists the three commands.
- [ ] **Step 5: Commit** `feat: workspace, config and CLI skeleton`

### Task 2: Store — schema, migrations, users/sessions/tokens/projects/repos

**Files:**
- Create: `crates/gg-store/{Cargo.toml,migrations/0001_init.sql,src/lib.rs,src/users.rs,src/sessions.rs,src/tokens.rs,src/projects.rs,src/repos.rs,src/ref_log.rs}`
- Test: `#[sqlx::test]` tests inside each module

**Schema (0001_init.sql):**
- `users(id BIGSERIAL PK, username TEXT NOT NULL, email TEXT NOT NULL, display_name TEXT NOT NULL, password_hash TEXT NULL, is_admin BOOL NOT NULL DEFAULT false, created_at TIMESTAMPTZ NOT NULL DEFAULT now())`, unique index on `lower(username)` and `lower(email)`.
- `sessions(token_hash BYTEA PK, user_id BIGINT FK→users ON DELETE CASCADE, expires_at TIMESTAMPTZ NOT NULL, created_at …)`
- `access_tokens(id BIGSERIAL PK, user_id FK, name TEXT, token_hash BYTEA UNIQUE, created_at, last_used_at TIMESTAMPTZ NULL)`
- `projects(id BIGSERIAL PK, slug TEXT UNIQUE NOT NULL, name TEXT, description TEXT NOT NULL DEFAULT '', created_by FK users, created_at)`
- `project_members(project_id FK CASCADE, user_id FK CASCADE, role TEXT CHECK (role IN ('owner','maintainer','developer','reporter','guest')), PRIMARY KEY(project_id,user_id))`
- `repositories(id BIGSERIAL PK, project_id FK CASCADE, name TEXT NOT NULL, default_branch TEXT NOT NULL DEFAULT 'main', created_at, UNIQUE(project_id,name))`
- `ref_updates(id BIGSERIAL PK, repo_id FK CASCADE, user_id FK, ref_name TEXT, old_oid TEXT NULL, new_oid TEXT NULL, created_at)`

**Interfaces (Produces):**
- `gg_store::Store { pool: PgPool }`, `Store::connect(url: &str) -> Result<Store, StoreError>`, `Store::migrate(&self) -> Result<(), StoreError>` (uses `sqlx::migrate!()`).
- `enum Role { Owner, Maintainer, Developer, Reporter, Guest }` with `Ord` (Guest lowest) and `as_str()/FromStr`.
- Row structs: `User {id:i64, username, email, display_name, password_hash: Option<String>, is_admin: bool, created_at}`, `Project {id, slug, name, description, created_by, created_at}`, `Repository {id, project_id, name, default_branch, created_at}`.
- Methods on `Store` (all `async`, `Result<_, StoreError>`):
  `create_user(NewUser{username,email,display_name,password_hash:Option<String>,is_admin}) -> User`, `user_by_username(&str) -> Option<User>` (case-insensitive), `user_by_id(i64) -> Option<User>`,
  `create_session(user_id, token_hash: &[u8], expires_at) `, `session_user(token_hash) -> Option<User>` (ignores expired), `delete_session(token_hash)`,
  `create_token(user_id, name, token_hash) -> i64`, `token_user(token_hash) -> Option<User>` (updates `last_used_at`), `list_tokens(user_id) -> Vec<TokenInfo{id,name,created_at,last_used_at}>`, `delete_token(user_id, id) -> bool`,
  `create_project(slug, name, description, owner_id) -> Project` (inserts owner membership in same transaction), `project_by_slug(&str) -> Option<Project>`, `projects_for_user(user_id, is_admin) -> Vec<Project>`, `member_role(project_id, user_id) -> Option<Role>`, `set_member(project_id, user_id, Role)`,
  `create_repo(project_id, name) -> Repository`, `repo_by_name(project_id, &str) -> Option<Repository>`, `repos_for_project(project_id) -> Vec<Repository>`,
  `log_ref_updates(repo_id, user_id, &[RefUpdate])` (uses `gg_backend::RefUpdate`).
- `StoreError::{Conflict(String) /*unique violation*/, Db(sqlx::Error), Migrate(..)}`.

- [ ] **Step 1: Write failing tests:** `create_and_find_user_case_insensitive`, `duplicate_username_is_conflict`, `expired_session_returns_none`, `token_lookup_updates_last_used`, `create_project_makes_creator_owner`, `duplicate_repo_name_in_project_is_conflict`, `projects_for_user_filters_by_membership` (admin sees all).
- [ ] **Step 2: Run** `DATABASE_URL=… cargo test -p gg-store` → FAIL.
- [ ] **Step 3: Implement** migrations and methods with `sqlx::query`/`query_as` (runtime). Map Postgres error code `23505` → `Conflict`.
- [ ] **Step 4: Run** `cargo test -p gg-store` → PASS.
- [ ] **Step 5: Commit** `feat(store): postgres schema and data access`

### Task 3: Backend trait (`gg-backend`)

**Files:** Create `crates/gg-backend/{Cargo.toml,src/lib.rs}`

**Interfaces (Produces):**
```rust
pub struct ObjectId([u8; 20]);           // Display = 40 lowercase hex; FromStr; Copy/Eq/Hash/Ord
pub struct RefEntry { pub name: String, pub oid: ObjectId }
pub struct RefUpdate { pub name: String, pub old: Option<ObjectId>, pub new: Option<ObjectId> }
pub enum Service { UploadPack, ReceivePack }  // fn name(&self) -> &'static str: "git-upload-pack"/"git-receive-pack"
pub type BoxRead = Pin<Box<dyn AsyncRead + Send>>;
#[derive(thiserror::Error)] pub enum GitError { NotFound, Io(std::io::Error), Protocol(String), Process(String) }
#[async_trait]
pub trait GitBackend: Send + Sync {
    async fn init_bare(&self, repo: &Path, default_branch: &str) -> Result<(), GitError>;
    async fn list_refs(&self, repo: &Path) -> Result<Vec<RefEntry>, GitError>; // sorted by name; includes HEAD target? no: only refs/*
    async fn advertise(&self, repo: &Path, svc: Service, protocol: Option<&str>) -> Result<Vec<u8>, GitError>; // raw advertisement, WITHOUT the "# service=" preamble
    async fn serve(&self, repo: &Path, svc: Service, protocol: Option<&str>, input: BoxRead) -> Result<BoxRead, GitError>; // streaming stateless-rpc
}
pub fn diff_refs(before: &[RefEntry], after: &[RefEntry]) -> Vec<RefUpdate>; // created/updated/deleted, sorted by name
```
- [ ] **Step 1: Failing tests:** `object_id_roundtrips_hex`, `object_id_rejects_bad_hex` (39 chars, non-hex), `diff_refs_detects_create_update_delete`.
- [ ] **Step 2: Run** `cargo test -p gg-backend` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `feat(backend): GitBackend trait and core types`

### Task 4: Git-binary backend (`gg-gitcli`)

**Files:** Create `crates/gg-gitcli/{Cargo.toml,src/lib.rs}`, test `crates/gg-gitcli/tests/backend.rs`

**Interfaces:**
- Consumes: Task 3 trait/types.
- Produces: `pub struct GitCliBackend { git: PathBuf }`, `GitCliBackend::new() -> Result<Self, GitError>` (locates `git` on PATH, errors with `GitError::Process("git binary not found")`), `impl GitBackend for GitCliBackend`.

Approach: `tokio::process::Command`; `init_bare` = `git init --bare -b <branch>`; `list_refs` = `git for-each-ref --format=%(objectname) %(refname)`; `advertise` = `git <upload-pack|receive-pack> --stateless-rpc --advertise-refs <repo>`; `serve` = same with `--stateless-rpc`, piping `input` to stdin in a spawned task and returning stdout as `BoxRead`; stderr captured, non-zero exit logged. Set env `GIT_PROTOCOL=<protocol>` when given. Clear `GIT_DIR`-style inherited env vars.

- [ ] **Step 1: Failing tests** (tempdir repos; full client round-trips through `serve` are covered end-to-end in Task 5):
  - `init_creates_bare_repo_with_default_branch` (HEAD file contains `ref: refs/heads/main`).
  - `list_refs_after_local_push`: create a working repo with one commit, `git push <bare> main` directly, `list_refs` returns `refs/heads/main` with that commit id.
  - `advertise_upload_pack_v0_contains_ref`: output contains the commit hex and `refs/heads/main`.
  - `advertise_v2_lists_capabilities`: with protocol `version=2`, output contains `version 2` and `ls-refs`.
- [ ] **Step 2: Run** `cargo test -p gg-gitcli` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `feat(gitcli): git-binary backend`

### Task 5: Server core, auth and smart-HTTP git endpoints

**Files:**
- Create: `crates/gg-server/src/{state.rs,error.rs,auth.rs,slug.rs,git_http.rs,lib.rs}`; modify `main.rs` (`serve`, `migrate`, `admin create-user` real)
- Test: `crates/gg-server/tests/git_http.rs`, `crates/gg-server/tests/common/mod.rs`

**Interfaces:**
- Consumes: `Store` (Task 2), `GitBackend` (Tasks 3/4), `Config` (Task 1).
- Produces:
  - `AppState { store: Store, git: Arc<dyn GitBackend>, config: Arc<Config> }`; `pub fn router(state: AppState) -> axum::Router`; `pub async fn build_state(cfg: Config) -> anyhow::Result<AppState>` (creates `data_dir/repos`, picks backend by `git_mode`; `Native` → error "native git mode arrives in milestone 3").
  - `auth::hash_password(&str) -> String` (argon2id default params), `auth::verify_password(hash, pw) -> bool`, `auth::new_token() -> (String /*plaintext, prefix "ggp_" + 40 base32 chars*/, Vec<u8> /*sha256*/)`.
  - Extractors: `CurrentUser(User)` (from cookie `gg_session` or `Authorization: Bearer <token>`), `MaybeUser(Option<User>)`. Cookie-authenticated mutating requests (POST/PUT/PATCH/DELETE) require header `X-Gamegit-Csrf: 1`, else 403.
  - `slug::validate(&str) -> Result<(), ApiError>` (rules in Global Constraints).
  - `repo_dir(cfg, repo_id) -> PathBuf` = `data_dir/repos/{id}.git`.
- Git routes (axum): `GET /{project}/{repo_git}/info/refs?service=…`, `POST /{project}/{repo_git}/git-upload-pack`, `POST /{project}/{repo_git}/git-receive-pack`, where `repo_git` must end in `.git`.
  - Auth: HTTP Basic `username:secret` where secret is a PAT (`ggp_…`) or the account password. Missing/invalid → 401 + `WWW-Authenticate: Basic realm="gamegit"`. Read needs role ≥ Reporter; push needs ≥ Developer; admins always allowed. Authenticated user without membership → 404 (do not reveal existence); member lacking write → 403.
  - info/refs response: `Content-Type: application/x-<service>-advertisement`, `Cache-Control: no-cache`. If protocol is not v2: body = pkt-line `# service=<service>\n` + `0000` + advertisement. If `Git-Protocol` header contains `version=2`: body = advertisement only.
  - POST: decompress when `Content-Encoding: gzip`; stream body into `serve`; respond `Content-Type: application/x-<service>-result`, streaming.
  - Receive-pack: `list_refs` before, run, `list_refs` after (after the output stream ends), `store.log_ref_updates(diff_refs(..))`.

- [ ] **Step 1: Failing tests** (`tests/common` spins up router on a random port with `#[sqlx::test]` pool, temp data dir, creates user `alice` (password `pw-alice-123`), project `guild`, repo `castle`, user `bob` non-member):
  - `push_then_clone_roundtrip`: push commit with `git push http://alice:pw@…/guild/castle.git main`, fresh `git clone` sees same HEAD commit; `ref_updates` has 1 row.
  - `clone_protocol_v2`: `git -c protocol.version=2 clone` succeeds.
  - `clone_with_gzip_request_body`: repo with 300 branches; clone succeeds (git gzips large negotiation bodies).
  - `push_with_token_works`: PAT as password.
  - `missing_credentials_get_401_with_basic_challenge` (raw HTTP check of header).
  - `non_member_gets_404`, `reporter_cannot_push_403`.
  - `serve_streams_large_push`: push a 50 MB random blob; succeeds and ref updated.
- [ ] **Step 2: Run** `cargo test -p gg-server --test git_http` → FAIL.
- [ ] **Step 3: Implement** state, auth, extractors, git_http, and real `migrate` / `admin create-user` commands.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `feat(server): auth and smart-HTTP git transport`

### Task 6: REST API v1

**Files:** Create `crates/gg-server/src/api/{mod,session,tokens,projects,repos,admin}.rs`; test `crates/gg-server/tests/api.rs`

**Interfaces (Produces, JSON, all under `/api/v1`):**
- `POST /session {username,password}` → 200 `UserDto` + `Set-Cookie: gg_session=<token>; HttpOnly; SameSite=Lax; Path=/` (Secure when `public_url` is https); 401 on bad creds. `DELETE /session` → 204. `GET /me` → `UserDto {id, username, display_name, email, is_admin}`.
- `GET /tokens` → `[TokenInfo]`; `POST /tokens {name}` → 201 `{id, name, token}` (plaintext only here); `DELETE /tokens/{id}` → 204/404.
- `GET /projects` → `[ProjectDto {slug,name,description,role}]`; `POST /projects {slug,name,description}` → 201 (any logged-in user; creator = owner) ; `GET /projects/{slug}` → ProjectDto or 404.
- `GET /projects/{slug}/repos` → `[RepoDto {name, default_branch, clone_url, created_at}]`; `POST /projects/{slug}/repos {name}` → 201 (role ≥ Maintainer; calls `git.init_bare`); `GET /projects/{slug}/repos/{name}` → RepoDto + `refs: [{name, oid}]`.
- `POST /projects/{slug}/members {username, role}` (≥ Maintainer; cannot grant Owner unless Owner).
- `POST /admin/users {username,email,display_name,password,is_admin}` (admin only).
- Errors: JSON `{error: {code, message}}` with codes `bad_request|unauthorized|forbidden|not_found|conflict|internal`.
- `clone_url` = `{public_url}/{project}/{repo}.git`.

- [ ] **Step 1: Failing tests:** `login_sets_cookie_and_me_works`, `bad_password_401`, `mutation_without_csrf_header_403`, `bearer_token_needs_no_csrf`, `create_project_and_repo_flow` (repo dir exists on disk, `refs` empty), `rejects_invalid_slugs` (`../x`, `Foo`, `a.git`, `''`, 64-char name → 400; assert nothing created under `data_dir/repos`), `developer_cannot_create_repo_403`, `token_create_list_delete`, `admin_creates_user`, `non_admin_cannot_create_user_403`.
- [ ] **Step 2: Run** `cargo test -p gg-server --test api` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `feat(api): sessions, tokens, projects and repositories`

### Task 7: Forge — procedural texture engine (TypeScript)

**Files:**
- Create: `web/` Vite React-TS app (`package.json`, `vite.config.ts` with dev proxy `/api` + `*.git` → `http://127.0.0.1:3000`, `tsconfig.json`, `index.html`), `web/src/forge/{rng.ts,noise.ts,px.ts,palettes.ts,wood.ts,parchment.ts,metal.ts,cloth.ts,stone.ts,misc.ts,sprites.ts,index.ts}`
- Test: `web/src/forge/forge.test.ts` (vitest)

Port the generators from the approved mockup (`.superpowers/brainstorm/*/content/guild-hall-pixel-v3.html`, `<script>` section) into typed modules; same algorithms, same palettes, same constant `ART_PX = 3`.

**Interfaces (Produces):**
```ts
export type TexKind = 'stone'|'wood'|'woodframe'|'parchment'|'brass'|'woodbtn'|'leather'|'wax'|'cloth'|'ironframe'|'iron'|'vial'|'rod'|'shieldb'|'shieldi';
export interface TexOpts { dir?: 'h'|'v'; plank?: number; dark?: boolean; lift?: number; nails?: boolean; t?: number; torn?: boolean; color?: 'red'|'green'|'blue'; both?: boolean; frac?: number }
export class Px { constructor(w: number, h: number); readonly w: number; readonly h: number; readonly data: Uint8ClampedArray; set(x,y,rgb,a?): void; alpha(x,y): number }
export function generate(kind: TexKind, w: number, h: number, seed: number, opts?: TexOpts): Px; // w,h in art pixels
export function fitting(seed: number, flipX: boolean, flipY: boolean): Px;
export type SpriteName = 'sword'|'eye'|'skull'|'pin'|'scroll'|'door'|'coin'|'avatar';
export function sprite(name: SpriteName, flip?: boolean): Px;
export function seedFrom(key: string): number; // FNV-1a 32-bit of the key
export function toDataUrl(px: Px): string;      // browser only (canvas)
```
- [ ] **Step 1: Failing tests:** `same_seed_same_pixels` (every kind, 60×20), `different_seed_differs`, `torn_parchment_has_transparent_border_pixels`, `woodframe_inner_area_transparent` (t=8, center pixel alpha 0), `sprites_have_dark_outline` (every non-transparent edge pixel of `sword` borders an outline pixel of color `#120a06`), `seedFrom_is_stable` (`seedFrom('quest:12') === seedFrom('quest:12')`, differs from `'quest:13'`).
- [ ] **Step 2: Run** `cd web && npx vitest run src/forge` → FAIL.
- [ ] **Step 3: Implement** (ported code).
- [ ] **Step 4: Run** → PASS; `npx tsc --noEmit` clean.
- [ ] **Step 5: Commit** `feat(web): forge procedural texture engine`

### Task 8: Themed UI kit + app pages, embedded in server

**Files:**
- Create: `web/src/ui/{useTexture.ts,Textured.tsx,Frame.tsx,Button.tsx,Plaque.tsx,Notice.tsx,Ribbon.tsx,Sprite.tsx,ContextMenu.tsx,Tooltip.tsx,Input.tsx,theme.css}`, `web/src/api.ts`, `web/src/pages/{Login,Projects,Project,Repo,Tokens}.tsx`, `web/src/App.tsx`, `web/src/main.tsx`
- Create: `crates/gg-server/src/web.rs` (rust-embed `#[folder = "../../web/dist"] #[allow_missing = true]`; serves files, SPA fallback to `index.html` for non-`/api`, non-`.git` GET paths; if `config.web_dir` is set, serve from disk instead)
- Test: `web/src/ui/ui.test.tsx` (vitest + @testing-library/react, jsdom with canvas stubbed), `crates/gg-server/tests/web.rs`

**Interfaces:**
- Consumes: forge (Task 7), API (Task 6).
- Produces:
  - `useTexture(ref, kind, seedKey: string, opts?)` → sets `background-image` from a cache keyed `(kind, w, h, seed, opts)`; regenerates on `ResizeObserver` size change (debounced 100 ms).
  - Components: `<Frame kind="wood"|"iron" seedKey fittings?>`, `<Button variant="brass"|"wood"|"wax"|"shield" …>` (native `<button>`, keyboard focus ring = 2px brass outline), `<Plaque active?>` (nav), `<Notice seedKey torn?>`, `<Ribbon color>`, `<Sprite name scale>`, `<ContextMenu items>` (opens on right-click; Shift+right-click shows native menu; Esc closes; arrow-key navigation), `<Tooltip text>` (hanging sign), `<TextInput>` (parchment strip).
  - `api.ts`: typed fetch wrapper adding `X-Gamegit-Csrf: 1` and `credentials: 'same-origin'`.
- Pages: Login (parchment card on stone), Projects (quest-board-style grid of project notices + "Found a project" brass button opening a form), Project (repos list, create repo for maintainers), Repo (clone URL with copy button, refs list in a clean code-style panel), Tokens (create/list/delete PATs; token shown once). Top beam nav as in mockup; themed scrollbar + pixel sword cursor globally.
- Contrast rule: text on parchment uses ink `#2a1608`; light text on wood/cloth uses the 1-px outline style.

- [ ] **Step 1: Failing tests:** `button_is_keyboard_activatable`, `context_menu_opens_on_right_click_and_closes_on_escape`, `shift_right_click_does_not_open_custom_menu`, `login_form_posts_credentials` (mock fetch, asserts CSRF header); Rust: `serves_index_for_spa_routes` (`GET /projects/guild` returns HTML when `web_dir` points at a temp dir with `index.html`), `api_404_is_json_not_spa`.
- [ ] **Step 2: Run** `cd web && npx vitest run` and `cargo test -p gg-server --test web` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** both → PASS; `npm run build` produces `web/dist`; `cargo build -p gg-server --release` embeds it.
- [ ] **Step 5: Manual check:** run server, log in, create project + repo, clone/push from terminal, verify visually against the mockup (screenshot).
- [ ] **Step 6: Commit** `feat(web): themed UI kit and foundation pages`

### Task 9: Milestone wrap-up

- [ ] **Step 1:** `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, `cd web && npx vitest run && npx tsc --noEmit` all clean.
- [ ] **Step 2:** Update `docs/dev.md` with run instructions (`gamegit migrate`, `gamegit admin create-user`, `gamegit serve`, `npm run dev`).
- [ ] **Step 3: Commit** `chore: milestone 1 wrap-up`

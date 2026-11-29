# Milestone 4 — Code & Review Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Teams can browse code (files, commits, diffs, compare), open merge requests between branches of one repository, discuss them in threads and inline comments with applicable suggestions, approve them, and merge them (merge commit, squash, fast-forward). Each MR shows its score breakdown: a preview while it's open, and a final score stored when it merges, ready for M5 to turn into XP and gold.

**Architecture:**
- **Git access:** everything goes through the `GitBackend` trait. M4 adds read methods (commits, logs, trees, paths, file lists, rev resolution) and two write methods (`write_file` for suggestions, `delete_ref`) on both backends, under the shared conformance suite.
- **Diffs:** rendered server-side from blobs with `similar`, so both modes produce byte-identical hunks.
- **MRs:** live in PostgreSQL. The push handler in `git_http.rs` feeds ref updates to an MR service that tracks heads and bases, marks approvals stale and queues scoring.
- **Scoring:** a bounded background worker builds `gg_score::ScoreInput` from git plus the stored history. Merging holds the repository's push lock and does a compare-and-swap on the target ref. The DB transaction then marks the MR merged and stores the final score plus history rows.

**Tech Stack:**
- Backend: Rust 2024, axum 0.8, sqlx 0.8 (PostgreSQL), `similar` 3 (line diffs), `gg-score`, `gg-backend`.
- Frontend: React 19 + react-router 8 + TanStack Query 5, Vitest. No new npm runtime dependencies.

**Spec:** `docs/superpowers/specs/2026-11-27-gamegit-design.md`. Binding sections:
- §7: repositories and merge requests;
- §5.1 / §5.3 step 8: score stored with the MR, history window;
- §9: usability rules;
- §11 item 4.

## Global Constraints

- **API:**
  - REST/JSON under `/api/v1`.
  - Errors use the existing `ApiError` shape `{"error":{"code","message"}}`.
  - Every mutating request needs the existing CSRF header (`X-Gamegit-Csrf`) or token auth, exactly as the M1 extractors enforce.
- **Access:**
  - Non-members get **404** for every project-scoped route, including routes that address child objects by id. Child ids are always looked up *within* the MR or repository named in the path.
  - Roles (GitLab-like, spec §7):

    | Action | Minimum role |
    |---|---|
    | Read code, MRs and comments | Reporter |
    | Comment | Reporter |
    | Open MRs | Developer |
    | Approve | Developer |
    | Merge | Developer |
    | Apply suggestions | Developer |
    | Change project settings | Maintainer |

  - Authors cannot approve their own MR (spec §7).
- **Backend parity:** every new `GitBackend` method gets a conformance test in `crates/gg-server/tests/backend_conformance.rs` asserting both backends return equal results. Divergence is a bug (spec §4.1).
- **Revisions and paths:**
  - Revisions and paths travel as **query parameters** (`?rev=feature/x&path=src/a.rs`), never as path segments, because branch names contain `/`.
  - A path is rejected with 400 when it has an empty, `.` or `..` component, a NUL byte, or is longer than 4096 bytes.
- **Response bounds:**
  - Blob view: at most 1 MiB of text, otherwise `too_large: true`.
  - Diffs:
    - Per file: at most 1 MiB per side and 20 000 changed lines, otherwise `too_large`.
    - Per response: at most 300 files; beyond that, `truncated: true` and the overflow files are listed without hunks.
  - Logs: at most 100 commits per page.
  - Binary means a NUL byte in the first 8000 bytes, as in git.
- **Raw file serving:** responses carry:
  - `X-Content-Type-Options: nosniff`;
  - `Content-Security-Policy: sandbox; default-src 'none'`;
  - `Content-Type: text/plain; charset=utf-8` for text and `application/octet-stream` plus `Content-Disposition: attachment` for binary.

  Same-origin HTML/SVG must never execute.
- **Scoring:**
  - Scores are produced only by `gg_score::Scorer` with `ScoringProfile::default()`. No API, admin action or setting can change a stored score: no overrides.
  - A final score row is immutable. It stores `scorer_version` and the full `ScoreReport` JSON.
- **UI** (spec §9):
  - Dark only.
  - Code, diff and review views get the dominant screen area: diff column ≥ 70 % of the viewport width on ≥ 1280 px screens.
  - Code surfaces use the existing `--code-bg`/`--code-fg` with text contrast ≥ 7:1. Addition and deletion rows are tinted backgrounds with light text, never red text on brown.
  - Everything is keyboard-reachable.
  - A **plain mode** setting (stored in `localStorage` key `gg.plainMode`) removes textures and frames from code surfaces.
- **Offline:** no external requests, CDNs or fonts. No syntax-highlighting library in M4 (see ruling R6).
- **Commits:**
  - Conventional Commits, at least one per task, with a body that says *why*.
  - Trailer: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- **Tests:**
  - Run with `source "$HOME/.cargo/env"` and `DATABASE_URL=postgres://$USER@localhost/postgres`.
  - Server tests that touch git use the `both_backends!` macro.

## Rulings already made for this milestone

- **R1:** Blame is deferred to M8. Matching git's blame heuristics natively is a project of its own, and nothing in the M4 review flow depends on it.
- **R2:** Protected branches and pre-receive policy move to M7 (the roadmap says "protected branches polish" there). In M4, direct pushes to a target branch earn no score, so they can't farm XP.
- **R3:** Pipeline gating is a placeholder. The mergeability blockers list has room for `pipeline`, but CI arrives in M6.
- **R4:** An MR whose head becomes reachable from its target through a direct push is marked `merged` with `merge_method = 'push'` and gets **no** score. The UI says "merged outside Gamegit — no XP". This is the only way to keep "review gates XP".
- **R5:** Approvals are tied to the head they approved. A new head makes them stale: they're shown, but they don't count. This protects gold and XP from approve-then-push.
- **R6:** No syntax highlighting in M4. Monospace with line numbers keeps contrast guarantees simple, and tree-sitter-based highlighting can come later.
- **R7:** Comment and description markup is a minimal, safe subset rendered to React elements (never `innerHTML`):
  - paragraphs and line breaks;
  - inline `` `code` ``;
  - fenced code blocks;
  - fenced ```` ```suggestion ```` blocks.
- **R8:** Revisions resolve from a full 40-hex commit id, a full ref name, a branch name or a tag name (annotated tags peeled), in that order. Abbreviated ids are not supported.
- **R9:** Merge-time ordering. The ref update happens first, because git is the source of truth; the DB transaction follows. If the DB write fails after the ref moved, the next push or the reconcile in Task 5 marks the MR merged by detecting R4's condition. That case would lose the score, so it is logged at `error`.
- **R10:** Known-shape sets of base trees are cached in memory: an LRU of 8 entries keyed by `(repo_id, base_tree_oid, scorer_version)`. They are not persisted.

## Review Focus

1. **Attacker-controlled HTML or SVG in a repository opened through the raw endpoint** must download or show as plain text, never run script on the Gamegit origin. Test: Task 3, `raw_html_is_not_rendered_as_html`.
2. **Two merge clicks, or a merge racing a push to the target branch:**
   - exactly one merge happens;
   - the loser gets 409 `target_moved` or `not_open`;
   - the target ref moves once;
   - exactly one final score row exists.

   Tests: Task 8, `concurrent_merges_merge_once` and `merge_with_stale_target_is_conflict`.
3. **Binary, non-UTF-8, huge and oddly named files** (spaces, `ü`, leading `-`) show as summaries or lossy text, with bounded responses and no 500. Tests: Task 3, `large_and_binary_files_are_summarized` and `unicode_and_dash_paths_browse`.
4. **Cross-project id guessing:** a comment id, approval or MR number from project A, addressed through project B's URL, gives 404. A reporter cannot open, approve or merge, and an author cannot approve. Tests: Task 7, `comment_ids_are_scoped_to_mr`; Task 5, `mr_endpoints_enforce_roles`; Task 7, `author_cannot_approve_own_mr`.
5. **Force-pushed or deleted source branch, or rewritten target, while an MR is open:**
   - head and base update;
   - approvals become stale;
   - the score is recomputed;
   - a deleted source shows a `source_missing` blocker instead of failing.

   Tests: Task 5, `force_push_updates_head_and_base` and `deleted_source_branch_blocks_merge`; Task 7, `new_head_makes_approvals_stale`.

---

## File Structure

```
crates/gg-backend/src/lib.rs          + CommitInfo, TreeItem, EntryKind, FileEntry; trait methods (Task 1)
crates/gg-git/src/browse.rs           native read API: resolve, read_commit, log, read_tree, lookup_path, list_files
crates/gg-git/src/merge.rs            + write_file, delete_ref (native)
crates/gg-git/src/lib.rs              NativeBackend wiring for the new methods
crates/gg-gitcli/src/lib.rs           gitcli implementations
crates/gg-store/migrations/0002_review.sql
crates/gg-store/src/{merge_requests,comments,approvals,scores,settings}.rs
crates/gg-server/src/textdiff.rs      blob pair → FileDiff (hunks), limits, binary detection
crates/gg-server/src/code.rs          path validation, rev resolution helpers shared by APIs
crates/gg-server/src/api/code.rs      tree, blob, raw, commits, commit, compare, branches
crates/gg-server/src/mr/mod.rs        MR service: create, on_push, mergeability
crates/gg-server/src/mr/scoring.rs    ScoreInput building, shape cache, worker
crates/gg-server/src/mr/merge.rs      merge execution (merge/squash/ff)
crates/gg-server/src/api/mrs.rs       MR, comment, approval, suggestion, merge, score endpoints
crates/gg-server/src/api/settings.rs  project settings
crates/gg-server/tests/{code_api,mr_api,mr_merge,review_flow}.rs
web/src/api.ts                        + types and calls
web/src/text.tsx                      safe markup renderer (R7)
web/src/settings.ts                   plain mode
web/src/ui/DiffView.tsx, web/src/ui/CodeView.tsx, web/src/ui/ScoreBreakdown.tsx
web/src/pages/{RepoCode,Commits,Commit,Compare,MergeRequests,NewMergeRequest,MergeRequest,ProjectSettings}.tsx
docs/reviewing.md                     player-facing: MRs, approvals, merging, scores
docs/dev.md                           + code/MR API overview
```

---

### Task 1: Backend browse and write API on both backends

**Files:**
- Modify: `crates/gg-backend/src/lib.rs`, `crates/gg-git/src/{lib.rs,merge.rs}`, `crates/gg-gitcli/src/lib.rs`.
- Create: `crates/gg-git/src/browse.rs`.
- Test: `crates/gg-server/tests/backend_conformance.rs`, unit tests in `browse.rs`.

**Interfaces — Produces (in `gg-backend`):**
- Types:
  - `pub struct CommitInfo { pub id: ObjectId, pub tree: ObjectId, pub parents: Vec<ObjectId>, pub author: Signature, pub committer: Signature, pub message: String /* lossy UTF-8 */ }`
  - `pub enum EntryKind { Blob, Tree, Submodule }` (not `ItemKind`: `gg_score` already exports that name)
  - `pub struct TreeItem { pub name: String /* lossy */, pub mode: u32, pub oid: ObjectId, pub kind: EntryKind }`
  - `pub struct FileEntry { pub path: String, pub mode: u32, pub oid: ObjectId }`
- Trait methods (all async, `&self, repo: &Path`, …):
  - `resolve(rev: &str) -> Result<Option<ObjectId>>`: commit id per R8. A tag pointing at a non-commit gives `None`.
  - `read_commit(id) -> Result<CommitInfo>`: `NotFound` if the object is missing or not a commit.
  - `log(include: ObjectId, exclude: Option<ObjectId>, path: Option<&str>, skip: usize, limit: usize) -> Result<Vec<CommitInfo>>`.
  - `read_tree(tree: ObjectId) -> Result<Vec<TreeItem>>`: git tree order.
  - `lookup_path(commit: ObjectId, path: &str) -> Result<Option<TreeItem>>`: `""` = the root tree.
  - `list_files(tree: ObjectId) -> Result<Vec<FileEntry>>`: recursive; blobs and submodules sorted by path.
  - `write_file(tree: ObjectId, path: &str, content: &[u8]) -> Result<ObjectId>`: the path must name an existing blob. The mode is kept, the new blob and ancestor trees are written, and the new root tree is returned.
  - `delete_ref(name: &str, old: ObjectId) -> Result<()>`: compare-and-swap delete. A stale `old` is an error.
- `log` semantics: exactly `git rev-list [--] include ^exclude [-- path]` default order.
  - The queue is ordered by committer time; ties keep insertion order.
  - Uninteresting marks propagate to parents. The walk stops when every queued commit is uninteresting (no slop).
  - With `path`, history simplification works like git's default:
    - a non-merge is shown when its entry at `path` differs from its parent's;
    - a merge whose entry equals one parent's is hidden, and only the first such parent is followed;
    - otherwise the merge is shown and all parents are followed.
- gitcli commands:
  - `rev-parse --verify --end-of-options <rev>^{commit}`, after trying `refs/heads/<rev>` and `refs/tags/<rev>`;
  - `cat-file commit`;
  - `rev-list --skip --max-count [--] … -- path` + `cat-file --batch`;
  - `ls-tree -z`;
  - `ls-tree -r -z --full-tree`;
  - `write_file` via a temporary index: `GIT_INDEX_FILE` in a tempdir, `read-tree`, `hash-object -w --stdin`, `update-index --cacheinfo`, `write-tree`;
  - `update-ref -d --no-deref <name> <old>`.

- [ ] **Step 1: Failing conformance tests.** All compare native against git-binary on a scripted repository:
  - The scripted repository:
    - 12 commits on `main` with distinct dates;
    - a branch `feature/x` merged back with a merge commit;
    - a commit with equal timestamps on two branches;
    - an annotated tag `v1`;
    - a lightweight tag;
    - files `dir with space/ünï.rs`, `-dash.rs` and `bin.dat` (containing NULs);
    - a submodule entry via `git update-index --cacheinfo 160000`.
  - Tests:
    - `backends_agree_on_resolve`: `main`, `feature/x`, `v1` (peeled), `refs/heads/main`, a full oid, `nope` → `None`, a blob oid → `None`.
    - `backends_agree_on_log`: whole history; `exclude = main~3`; `path = "dir with space/ünï.rs"`; `skip = 2, limit = 3`.
    - `backends_agree_on_trees_and_paths`: `read_tree` at the root and in a subdirectory; `lookup_path` for a file, a directory, a missing path and the submodule; `list_files`.
    - `backends_agree_on_write_file`: same resulting tree id; `git fsck --strict` clean.
    - `delete_ref_is_cas`: a stale old value is an error and the ref stays; the correct old value deletes it.
  - Unit tests in `browse.rs`: `log_matches_git_rev_list_order` (against real `git rev-list` output on the same repo) and `path_log_simplifies_merges`.
- [ ] **Step 2: Run** `cargo test -p gg-server --test backend_conformance` and `cargo test -p gg-git browse`. Expected: FAIL (methods don't exist).
- [ ] **Step 3: Implement.** Types and trait in `gg-backend`, native in `browse.rs` (signature parsing `Name <email> <secs> <±hhmm>`) plus `merge.rs`, gitcli in `lib.rs`.
- [ ] **Step 4: Run** both commands, then `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): browse API (resolve, log, trees, file lists) and file writes on both backends`.

### Task 2: Review data model

**Files:**
- Create: `crates/gg-store/migrations/0002_review.sql`, `crates/gg-store/src/{merge_requests,comments,approvals,scores,settings}.rs`.
- Modify: `crates/gg-store/src/lib.rs` (types, mods).

**Interfaces — Produces:**
- **Tables:**
  - `projects` gains:
    - `required_approvals INT NOT NULL DEFAULT 1 CHECK (0..=10)`;
    - `merge_methods TEXT[] NOT NULL DEFAULT '{merge,squash,ff}'`.
  - `repositories` gains `next_mr_number BIGINT NOT NULL DEFAULT 1`.
  - `merge_requests`:
    - `id`, `repo_id`, `number` (`UNIQUE (repo_id, number)`), `title`, `description`, `author_id`;
    - `source_branch`, `target_branch`, `head_oid`, `base_oid NULL`;
    - `state CHECK IN ('open','closed','merged')`;
    - `merge_method NULL CHECK IN ('merge','squash','ff','push')`;
    - `merged_by NULL`, `merged_at NULL`, `merge_commit_oid NULL`;
    - `created_at`, `updated_at`, `closed_at NULL`.

    A partial unique index allows at most one open MR per `(repo_id, source_branch, target_branch)` with `state = 'open'`.
  - `mr_comments`:
    - `id`, `mr_id`, `author_id`, `parent_id NULL` (thread root; a reply's parent is always a root), `body`;
    - inline anchor, all NULL for general comments: `path`, `side CHECK IN ('old','new')`, `line INT`, `line_start INT NULL`, `commit_oid`, `context TEXT` (up to 3 source lines at creation);
    - `resolved BOOL NOT NULL DEFAULT false` (roots only), `suggestion_applied_oid NULL`;
    - `created_at`, `edited_at NULL`, `deleted BOOL`.
  - `mr_approvals`: `(mr_id, user_id)` primary key, `head_oid`, `created_at`.
  - `mr_scores`:
    - `id`, `mr_id`, `base_oid`, `head_oid`, `scorer_version`;
    - `status CHECK IN ('pending','ready','failed','too_large')`;
    - `report JSONB NULL`, `total_milli BIGINT NULL`, `is_final BOOL NOT NULL DEFAULT false`, `error TEXT NULL`, `created_at`.

    `UNIQUE (mr_id, base_oid, head_oid, scorer_version, is_final)`. A partial unique index allows one final row per MR.
  - `score_history`: `id`, `repo_id`, `author_id`, `mr_id`, `group_key`, `raw_milli BIGINT`, `merged_at`.
  - `shape_events`: `id`, `repo_id`, `mr_id`, `shape BYTEA (16)`, `kind CHECK IN ('added','removed')`, `at`.
- **Store API** (types `MergeRequest`, `MrState`, `Comment`, `NewComment`, `Approval`, `ScoreRow`, `ProjectSettings`, matching the columns):
  - `create_mr(repo_id, author_id, title, description, source, target, head_oid, base_oid) -> MergeRequest`: allocates `number` from `next_mr_number` in the same transaction, using `UPDATE … RETURNING`.
  - `mr_by_number(repo_id, number) -> Option<MergeRequest>`
  - `list_mrs(repo_id, state: Option<MrState>, limit, offset) -> Vec<MergeRequest>`, ordered by number descending.
  - `open_mrs_for_branch(repo_id, branch) -> Vec<MergeRequest>`: the branch is the source **or** the target.
  - `update_mr_text(id, title, description)`
  - `set_mr_state(id, from: MrState, to: MrState) -> bool`: guarded `WHERE state = from`.
  - `set_mr_refs(id, head_oid, base_oid)`
  - `add_comment(NewComment) -> Comment`; `comments_for_mr(mr_id) -> Vec<Comment>`; `comment_in_mr(mr_id, comment_id) -> Option<Comment>`; `edit_comment`; `delete_comment` (soft); `set_resolved(root_id, bool)`; `mark_suggestion_applied(id, oid)`.
  - `approve(mr_id, user_id, head_oid)` (upsert); `unapprove`; `approvals(mr_id) -> Vec<Approval>`.
  - `upsert_pending_score(mr_id, base, head, version) -> (ScoreRow, bool /*created*/)`; `finish_score(id, status, report, total, error)`; `latest_score(mr_id) -> Option<ScoreRow>`; `final_score(mr_id)`.
  - `merge_mr_tx(mr_id, merged_by, method, merge_commit_oid, final_report, history: &[(group_key, raw_milli)], shapes: &[(shape, kind)]) -> bool`: one transaction that does all of the following:
    - flips `open → merged`, guarded;
    - inserts the final score row;
    - inserts history and shape events.

    It returns false (and writes nothing) if the MR was not open.
  - `history_for(repo_id, author_id, since) -> BTreeMap<String, u64>` (summed per group key) and `shape_events_since(repo_id, since) -> (added: BTreeSet<[u8;16]>, removed: BTreeSet<[u8;16]>)`.
  - `project_settings(project_id) -> ProjectSettings` and `set_project_settings(project_id, &ProjectSettings)`.

- [ ] **Step 1: Failing `#[sqlx::test]` tests:**
  - `mr_numbers_are_per_repo_and_sequential`: two repos, 3 MRs each → 1, 2, 3 in each.
  - `one_open_mr_per_branch_pair`: second create → `Conflict`; allowed again once the first is closed.
  - `state_transition_is_guarded`
  - `merge_tx_is_once_only`: the second call returns false and leaves one final row and one set of history rows.
  - `history_sums_within_window`: rows older than `since` are excluded; sums are per key.
  - `reply_parent_must_be_root`: a reply to a reply → error.
  - `settings_roundtrip_and_check_constraint`: `required_approvals = 11` → error.
- [ ] **Step 2: Run** `cargo test -p gg-store`. Expected: FAIL.
- [ ] **Step 3: Implement** the migration and modules (existing `COLS`/`query_as` style).
- [ ] **Step 4: Run** `cargo test -p gg-store`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(store): merge requests, comments, approvals, scores and score history`.

### Task 3: Text diffs and the code-browsing API

**Files:**
- Create: `crates/gg-server/src/{textdiff.rs,code.rs}`, `crates/gg-server/src/api/code.rs`.
- Modify: `api/mod.rs`, `lib.rs`.
- Test: `crates/gg-server/tests/code_api.rs`, unit tests in `textdiff.rs`.

**Interfaces — Produces:**
- `textdiff`:
  - `pub struct Hunk { old_start, old_lines, new_start, new_lines: u32, lines: Vec<DiffLine> }`
  - `pub struct DiffLine { kind: LineKind /* Context|Add|Del */, old: Option<u32>, new: Option<u32>, text: String }`
  - `pub struct FileDiff { path, old_path: Option<String>, status: FileStatus /* added|deleted|modified|renamed */, old_oid, new_oid: Option<String>, binary, too_large: bool, additions, deletions: u32, hunks: Vec<Hunk> }`
  - `pub fn diff_blobs(old: Option<&[u8]>, new: Option<&[u8]>, context: usize) -> (Vec<Hunk>, u32, u32, bool /*binary*/, bool /*too_large*/)`: Myers via `similar`, context 3, lossy UTF-8. A missing trailing newline is shown as the line's text without `\n`, plus a flag `no_newline` on `DiffLine`.
  - `pub async fn diff_commits(st, dir, old: Option<ObjectId>, new: ObjectId) -> Result<DiffSet { files: Vec<FileDiff>, truncated: bool }>`: renames on, limits from Global Constraints.
- `code`:
  - `pub fn validate_path(p: &str) -> Result<&str, ApiError>`
  - `pub async fn resolve_rev(st, dir, rev: Option<&str>, default_branch) -> Result<ObjectId, ApiError>`: 404 with code `unknown_revision`.
- Routes, all under `/projects/{slug}/repos/{name}` and Reporter+:

  | Route | Response |
  |---|---|
  | `GET …/branches` | `[{name, oid, is_default}]` |
  | `GET …/tree?rev&path` | `{rev_oid, path, entries:[{name, kind, mode, oid}]}`; directories first, then by name |
  | `GET …/blob?rev&path` | `{path, oid, size, binary, too_large, text?: string}` |
  | `GET …/raw?rev&path` | bytes with the headers from Global Constraints |
  | `GET …/commits?rev&path&page` | page size 50: `{commits:[CommitDto], next_page?: number}`, where `CommitDto = {oid, short, title, message, author_name, author_email, authored_at, committer_name, committed_at, parents}` |
  | `GET …/commits/{oid}` | `{commit: CommitDto, diff: DiffSet}` against the first parent (empty tree for a root commit) |
  | `GET …/compare?base&head` | `{base_oid, head_oid, merge_base?, commits: [CommitDto] (head ^merge_base, max 250), diff: DiffSet}` |

- [ ] **Step 1: Failing tests:**
  - Unit (`textdiff`): `added_file_is_one_hunk`, `context_three_lines_and_merge_of_close_hunks`, `no_newline_at_eof_flag`, `binary_detected_by_nul`, `crlf_lines_are_kept_verbatim`, `over_limit_is_too_large`.
  - Integration (`both_backends!`, pushing with the real git client):
    - `tree_and_blob_browse`
    - `unicode_and_dash_paths_browse`: `dir with space/ünï.rs`, `-dash.rs`.
    - `bad_paths_are_400`: `../x`, `a//b`, `a/./b`.
    - `unknown_rev_is_404`
    - `commit_diff_matches_git_numstat`: additions and deletions equal `git diff --numstat` for each file.
    - `compare_lists_commits_since_merge_base`
    - `raw_html_is_not_rendered_as_html`: `index.html` → `text/plain`, `nosniff`, CSP `sandbox`; `bin.dat` → `attachment`.
    - `large_and_binary_files_are_summarized`: a 2 MiB text file is `too_large` with no text field; the binary file has `binary` and no hunks.
    - `non_member_gets_404_on_code_routes`
- [ ] **Step 2: Run** `cargo test -p gg-server textdiff` and `cargo test -p gg-server --test code_api`. Expected: FAIL.
- [ ] **Step 3: Implement.** Add `similar` to `gg-server`.
- [ ] **Step 4: Run** the same commands. Expected: PASS.
- [ ] **Step 5: Commit** `feat(server): code browsing API with server-side diffs and safe raw file serving`.

### Task 4: Web code browser and diff view

**Files:**
- Create:
  - `web/src/settings.ts`, `web/src/ui/{CodeView,DiffView}.tsx`;
  - `web/src/pages/{RepoCode,Commits,Commit,Compare}.tsx`;
  - tests `web/src/ui/diff.test.tsx`, `web/src/pages/code.test.tsx`.
- Modify: `web/src/api.ts`, `web/src/App.tsx` (routes), `web/src/pages/Repo.tsx` (becomes the code home: the clone box collapses into a header button and the tree of the default branch shows below), `web/src/ui/theme.css`.

**Interfaces — Produces:**
- `api.ts`: `branches`, `tree(slug, name, rev?, path?)`, `blob`, `rawUrl` (string builder), `commits(…, page)`, `commit(oid)`, `compare(base, head)`. Types `Branch`, `TreeEntry`, `Blob`, `CommitDto`, `FileDiff`, `Hunk`, `DiffLine`, `DiffSet` mirror Task 3.
- `settings.ts`: `usePlainMode(): [boolean, (v: boolean) => void]`, backed by `localStorage['gg.plainMode']`. Toggling it updates every mounted user (a `storage`-style event).
- `<CodeView text lines?>`: line-numbered monospace; each line number is an anchor `#L<n>`.
- `<DiffView files: FileDiff[]; mode: 'unified'|'split'; renderLineExtras?(file, line, side): ReactNode; onLineAction?(file, line, side, rangeStart?): void>`:
  - a file header row: path, rename arrow, `+a −d`, collapse button;
  - `binary` and `too_large` placeholders with a raw link;
  - `onLineAction` is exposed as a button per line number with `aria-label="Comment on line N"`. Shift+click on a second line number gives a range.
  - The mode is persisted in `localStorage['gg.diffMode']`.
- Routes (all keep `rev` and `path` in the query):
  - `/p/:slug/r/:name` (tree at the default branch)
  - `/p/:slug/r/:name/tree?rev&path`
  - `/p/:slug/r/:name/blob?rev&path`
  - `/p/:slug/r/:name/commits?rev&path`
  - `/p/:slug/r/:name/commit/:oid`
  - `/p/:slug/r/:name/compare?base&head`
- Page chrome: a branch switcher (select element) and breadcrumbs of the path; the README (`README.md` / `README`) at a tree root shows as plain text below the listing.

- [ ] **Step 1: Failing Vitest tests:**
  - `diff_unified_renders_add_and_del_rows_with_numbers`
  - `diff_split_puts_old_left_new_right`
  - `binary_and_too_large_show_placeholders`
  - `line_action_button_is_keyboard_reachable`: Tab reaches it; Enter calls `onLineAction`.
  - `plain_mode_removes_textured_frame_from_code`
  - `tree_page_links_dirs_and_files_with_encoded_query`: a branch `feature/x` and the path `dir with space` round-trip.
  - `a11y_contrast_of_diff_colors`: extend the existing contrast test so add/del row foreground vs background is ≥ 7:1.
- [ ] **Step 2: Run** `cd web && npx vitest run`. Expected: FAIL.
- [ ] **Step 3: Implement.** Diff rows use tinted backgrounds (`--diff-add-bg`, `--diff-del-bg`) with `--code-fg` text, plus `+`/`−` markers so color is never the only signal.
- [ ] **Step 4: Run** `cd web && npx vitest run && npx tsc -b --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(web): file browser, commit history and unified/split diff view with plain mode`.

### Task 5: Merge requests — lifecycle, push tracking, mergeability

**Files:**
- Create: `crates/gg-server/src/mr/mod.rs`, `crates/gg-server/src/api/mrs.rs` (MR routes only; later tasks extend it).
- Modify: `git_http.rs` (call `mr::on_push` after `log_ref_updates`, still under the push lock), `api/mod.rs`, `lib.rs`.
- Test: `crates/gg-server/tests/mr_api.rs`.

**Interfaces — Produces:**
- `mr::create(st, repo, author, title, description, source, target) -> Result<MergeRequest, ApiError>`:
  - both branches must exist and differ (400);
  - `head = tip(source)`, `base = merge_base(tip(target), head)`;
  - an unrelated history gives 400 `no_merge_base`;
  - title 1–200 characters after trimming; description ≤ 64 KiB.
- `mr::on_push(st, repo, updates: &[RefUpdate], pusher)`. For each `refs/heads/*` update and each open MR touching that branch:
  - If the source moved, `head` becomes the new tip.
  - If the source was deleted, `head` is kept and the source is flagged missing (computed, not stored).
  - Then `base` is recomputed.
  - If `head` is reachable from the target tip (`merge_base(head, target) == head`), the MR is marked merged by `push` (R4).
  - Otherwise `st.scoring.enqueue(mr.id)` is called (Task 6 provides `ScoringWorker`; this task adds `AppState.scoring` with a no-op `enqueue(&self, mr_id: i64)`).
- `mr::reconcile(st, repo)`: the same checks for all open MRs of a repository. It runs when an MR page is loaded, if more than 60 s have passed since the last reconcile of that repo (an in-memory timestamp map).
- `mr::mergeability(st, repo, mr, project_settings) -> Mergeability { can_merge: bool, blockers: Vec<Blocker>, conflicts: Vec<String> }`, where:
  - `Blocker ∈ { not_open, source_missing, target_missing, approvals { have, need }, conflicts, method_unavailable { method } }`;
  - conflicts come from `merge_commits(target_tip, head)`, cached in memory by `(target_tip, head)`.
- Routes, under `/projects/{slug}/repos/{name}/mrs`:

  | Route | Role / behaviour |
  |---|---|
  | `GET ?state=open\|closed\|merged\|all&page` | Reporter |
  | `POST` | Developer |
  | `GET /{number}` | Reporter; returns `MrDto { number, title, description, author, source_branch, target_branch, head_oid, base_oid, state, merge_method, merged_by, merged_at, merge_commit_oid, created_at, updated_at, source_missing, mergeability, approvals: [{user, head_oid, stale}], score_summary? }` |
  | `PATCH /{number}` | title/description: author or Maintainer+; `state: closed\|open`: author or Maintainer+. Reopening needs both branches present and no other open MR for the pair (409). |
  | `GET /{number}/diff` | `DiffSet` of `base..head` |
  | `GET /{number}/commits` | `head ^base`, max 250 |

- [ ] **Step 1: Failing tests** (`both_backends!`, git client pushes):
  - `create_mr_and_show`: number 1, head and base correct, `mergeability.blockers` has `approvals {have:0, need:1}`.
  - `create_validates_branches`: missing source, source equal to target, unrelated history → 400.
  - `duplicate_open_mr_is_409`
  - `force_push_updates_head_and_base`
  - `deleted_source_branch_blocks_merge`: `source_missing` is true; the blocker is present; the GET still returns 200.
  - `merge_by_push_marks_merged_without_score`: `git merge` locally plus a push to main gives `state = merged`, `merge_method = push`, no final score row.
  - `conflicting_branches_report_paths`
  - `mr_endpoints_enforce_roles`: a reporter's POST is 403; bob (non-member) gets 404 on list, show and diff; a guest member gets 403 on list.
  - `close_and_reopen`
- [ ] **Step 2: Run** `cargo test -p gg-server --test mr_api`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-server`. Expected: PASS, with the `git_http` suite still green.
- [ ] **Step 5: Commit** `feat(server): merge requests with push-driven head tracking and mergeability`.

### Task 6: Scoring service — preview while open

**Files:**
- Create: `crates/gg-server/src/mr/scoring.rs`.
- Modify: `state.rs` (scoring handle and shape cache), `mr/mod.rs` (real `enqueue`), `api/mrs.rs` (`GET /{number}/score`).
- Test: unit tests in `scoring.rs`, `crates/gg-server/tests/mr_api.rs` (new cases).

**Interfaces — Produces:**
- `pub async fn build_input(st, dir, repo_id, author_id, base, head, now) -> Result<ScoreInput, ScoreSkip>`:
  - **Changes:**
    - `diff_trees(base, head, renames = true)`, skipping submodules;
    - contents from `read_blob`, `None` for the absent side;
    - blobs over `profile.max_file_bytes` are still passed (the engine already zero-scores and reports them);
    - over 2000 changed files, or 64 MiB of total content, gives `ScoreSkip::TooLarge`.
  - **known:** `known_shapes(analysable files of list_files(tree(base)))` (R10 cache) ∪ the removed shapes from `shape_events_since(repo, now − history_window_days)`.
  - **recently_added:** the added shapes from the same window.
  - **history:** `history_for(repo, author, now − window)`.
  - **rules:** default.
- `pub fn shape_delta(changes: &[FileChange]) -> Vec<([u8;16], ShapeKind)>`:
  - `added = known_shapes(new sides) − known_shapes(old sides)`;
  - `removed = known_shapes(old sides) − known_shapes(new sides)`.

  It is stored at merge by Task 8.
- `pub struct ScoringWorker`:
  - `enqueue(mr_id)`; at most 2 concurrent jobs (semaphore);
  - the scorer runs in `spawn_blocking`;
  - the row comes from `upsert_pending_score(mr, base, head, SCORER_VERSION)`: if the created flag is false and the row is `ready`, the job is skipped;
  - results are written with `finish_score`; a panic in the scorer becomes `failed` with the message.
- `pub async fn score_now(st, mr) -> Result<ScoreReport, ApiError>`: synchronous variant used by merge (Task 8). It never reuses a preview row, because history may have changed since.
- `GET /{number}/score` → `{status, scorer_version, base_oid, head_oid, is_final, total_milli?, points?, report?: ScoreReport, error?}`. `points` is `ScoreReport::points()`. A merged MR returns its final row; an open MR returns the latest row for the current `(base, head)`, or `pending` (enqueueing it).

- [ ] **Step 1: Failing tests:**
  - Unit:
    - `shape_delta_added_and_removed`;
    - `build_input_uses_history_window` (fake store rows 20 days old are ignored, 3 days old are included);
    - `oversized_change_is_skipped`.
  - Integration:
    - `preview_score_appears_after_push`: poll `GET score` until `ready`, at most 10 s. The total equals `gg_score::score` run directly on the same files with known shapes from base.
    - `reformat_only_mr_scores_zero`: `rustfmt`-style whitespace change → `total_milli == 0`.
    - `new_push_rescores`: the head changes, then a new ready row with the new head.
    - `score_endpoint_never_accepts_writes`: POST, PUT and PATCH on `/score` → 405.
- [ ] **Step 2: Run** `cargo test -p gg-server scoring` and `cargo test -p gg-server --test mr_api`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the same commands. Expected: PASS.
- [ ] **Step 5: Commit** `feat(server): background MR scoring with history window and copy-shape tracking`.

### Task 7: Comments, threads, suggestions, approvals

**Files:**
- Modify: `crates/gg-server/src/api/mrs.rs`, `mr/mod.rs`.
- Test: `crates/gg-server/tests/mr_api.rs` (new cases).

**Interfaces — Produces:**
- Comment routes, under `…/mrs/{number}`:
  - `GET /comments` → `[CommentDto { id, author, body, parent_id, path?, side?, line?, line_start?, commit_oid?, context?, outdated, resolved, suggestion?: {lines: string[], applied_oid?}, created_at, edited_at, deleted }]`.
    - `outdated` = the blob at `path` on the comment's side differs between `commit_oid` and the current head (side `new`) or base (side `old`).
    - Deleted comments come back with an empty body.
  - `POST /comments {body, parent_id?, path?, side?, line?, line_start?}`: Reporter+.
    - An inline anchor must refer to a line that exists in the current diff's file on that side, otherwise 400.
    - `commit_oid` is set to the current head (side `new`) or base (side `old`), and `context` is snapshotted.
    - Replies inherit the root's anchor and must not carry their own.
  - `PATCH /comments/{id} {body}`: the author only. `DELETE /comments/{id}`: the author or Maintainer+.
  - `POST /comments/{id}/resolve {resolved: bool}`: roots only. Allowed for the MR author, the comment author or Maintainer+.
- `POST /comments/{id}/apply`: Developer+, open MR, side `new`, not outdated, and the body contains exactly one ```` ```suggestion ```` block.
  - It replaces lines `line_start..=line` (or `line`) of the head blob with the block's lines, keeping the file's line ending style and final newline.
  - Then `write_file`, then `commit_tree` with parent `head`, message `Apply suggestion to <path>\n\nSee merge request <slug>/<repo>!<n>`, author = committer = the applier (display name, account email, now, +0000).
  - Then `update_ref(source, old = head)` under the push lock, `log_ref_updates`, and the `mr::on_push` path.
  - A stale head gives 409 `head_moved`.
- `POST /approve` and `DELETE /approve`:
  - Developer+; the author gets 403 `own_mr`; the MR must be open;
  - the approval records the current head.
  - `mergeability.approvals.have` counts only non-stale approvals (R5).

- [ ] **Step 1: Failing tests:**
  - `general_and_inline_comments_with_replies`
  - `inline_anchor_must_exist_in_diff`
  - `reply_to_reply_is_400`
  - `comment_ids_are_scoped_to_mr`: a comment id from MR 1 in project `guild`, used under project `other`'s MR URL → 404.
  - `outdated_after_line_changes`
  - `resolve_thread_permissions`
  - `apply_suggestion_commits_to_source`: the new head's file has the suggested lines, `git fsck` is clean, and the MR head is updated.
  - `apply_suggestion_on_stale_head_is_409`
  - `author_cannot_approve_own_mr`
  - `new_head_makes_approvals_stale`: approve, push → `have` = 0, the approval is listed with `stale: true`.
  - `reporter_cannot_approve`
- [ ] **Step 2: Run** `cargo test -p gg-server --test mr_api`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-server`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(server): review threads, inline comments, applicable suggestions and head-bound approvals`.

### Task 8: Merging and project settings

**Files:**
- Create: `crates/gg-server/src/mr/merge.rs`, `crates/gg-server/src/api/settings.rs`.
- Modify: `api/mrs.rs`, `api/mod.rs`.
- Test: `crates/gg-server/tests/mr_merge.rs`.

**Interfaces — Produces:**
- `POST …/mrs/{number}/merge {method: 'merge'|'squash'|'ff', message?: string}`: Developer+. Steps:
  1. Take the push lock.
  2. Re-read the MR; if it is not open, 409 `not_open`.
  3. Re-read the tips. Recompute mergeability; any blocker gives 409 `{code: "blocked", blockers}`.
  4. Compute `score_now` and `shape_delta`.
  5. Build the result for the chosen method:

     | Method | Result |
     |---|---|
     | `merge` | `merge_commits(target, head)` → tree; commit with parents `[target, head]`, message `Merge branch '<source>' into '<target>'\n\n<title>\n\nSee merge request <slug>/<repo>!<n>` |
     | `squash` | the same tree; parents `[target]`; message `message` or `<title>\n\n<description>`; author = MR author, committer = merger |
     | `ff` | requires `base == target tip`, otherwise 409 `ff_impossible`; no commit; new = head |

  6. `update_ref(target, old = target_tip, new)`. A CAS failure gives 409 `target_moved`.
  7. `log_ref_updates` (as the merger).
  8. `merge_mr_tx(…)` with the final report, `report.groups` as history and the shape delta. On failure, follow R9.
  9. Release the lock, then call `mr::on_push` for the target update so other MRs targeting the branch get new bases.

  The response is the updated `MrDto` plus `final_points`.
- Signatures: name = the user's display name, email = the account email, time = now, offset 0.
- Settings routes:
  - `GET /projects/{slug}/settings` (Reporter+) → `{required_approvals, merge_methods}`.
  - `PUT` (Maintainer+): validates `0..=10` and a non-empty subset of `merge`, `squash`, `ff`.

- Internal entry point: `pub async fn execute(st, repo, mr, method, message, merger, expected_target: ObjectId) -> Result<MergeResult, ApiError>`. The handler reads `expected_target` fresh under the push lock; a stale value makes the compare-and-swap in step 6 fail.

- [ ] **Step 1: Failing tests** (`both_backends!`):
  - `merge_commit_method`: the target has a two-parent commit, the MR is merged, a final score row exists, `git fsck` is clean.
  - `squash_method_single_parent_author_is_mr_author`
  - `ff_method_moves_target_to_head` and `ff_impossible_when_target_advanced`
  - `merge_blocked_without_approvals`: 409 with `blockers[0].kind = "approvals"`.
  - `merge_with_stale_target_is_conflict`: call `execute` with `expected_target` = the previous tip after a push moved the target → 409 `target_moved`; target ref unchanged, MR still open, no final row.
  - `concurrent_merges_merge_once`: 2 parallel merge calls of the same MR give one 200 and one 409; one final score row; the target moved once.
  - `final_score_written_with_history`: `score_history` rows equal `report.groups`.
  - `second_mr_by_same_author_gets_diminishing_returns`: splitting work into two MRs over the same file is worth no more than one MR, matching `gg_score` directly.
  - `merge_method_disabled_by_settings_is_blocked`
  - `settings_permissions_and_validation`
- [ ] **Step 2: Run** `cargo test -p gg-server --test mr_merge`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(server): merge commit, squash and fast-forward merges with final scores; project review settings`.

### Task 9: Web merge-request pages and settings

**Files:**
- Create:
  - `web/src/text.tsx`, `web/src/ui/ScoreBreakdown.tsx`;
  - `web/src/pages/{MergeRequests,NewMergeRequest,MergeRequest,ProjectSettings}.tsx`;
  - tests `web/src/text.test.tsx`, `web/src/pages/mr.test.tsx`.
- Modify: `web/src/api.ts`, `App.tsx`, `pages/Project.tsx` (settings link for Maintainer+), `pages/Repo.tsx` (MR tab), `theme.css`.

**Interfaces — Produces:**
- `text.tsx`: `renderText(src: string): ReactNode` (R7), and `parseSuggestion(body): string[] | null`.
- Routes:
  - `/p/:slug/r/:name/mrs?state`
  - `/p/:slug/r/:name/mrs/new?source&target`: the branch pickers show a compare preview using `DiffView`.
  - `/p/:slug/r/:name/mrs/:number?tab=overview|changes|commits|score`
  - `/p/:slug/settings`
- MR page:
  - The header shows the title, a state ribbon, `source → target`, the author and a score badge (`⚔ 12 pts`, or "pending").
  - **Overview:**
    - the description;
    - an approvals panel with an Approve/Revoke button and stale approvals greyed out with "approved an older version";
    - the merge widget: a method select limited to the project's methods, a squash message field, a Merge button that shows the blockers in plain words and lists conflict paths when present;
    - general threads and a new-comment form.
  - **Changes:** `DiffView` with inline threads under their lines (via `renderLineExtras`). The line action opens a comment form with a "Suggest change" button, which prefills a suggestion block with the line's current text. Resolve/unresolve and Apply buttons appear where permitted.
  - **Commits:** a list.
  - **Score:** `<ScoreBreakdown report status is_final>`:
    - the total;
    - "Preview — the final score is computed when the MR merges" or "Final (scorer v1)";
    - items grouped by file with kind labels (same names as `score_cli::kind_name`) and points with three decimals;
    - reasons with line numbers that link to `?tab=changes#<path>-L<line>`;
    - `merge_method = push` shows "merged outside Gamegit — no XP".
- Polling: the MR query refetches every 5 s while the score is `pending`.

- [ ] **Step 1: Failing Vitest tests:**
  - `render_text_never_injects_html` (`<img onerror>` shows as literal text)
  - `render_text_fences_and_suggestion`
  - `mr_overview_shows_blockers_in_words`
  - `approve_button_hidden_for_author`
  - `merge_widget_offers_only_allowed_methods`
  - `inline_comment_form_submits_anchor` (path, side, line in the request body)
  - `suggest_change_prefills_current_line`
  - `score_breakdown_groups_by_file_and_labels_preview`
  - `merged_by_push_shows_no_xp_notice`
- [ ] **Step 2: Run** `cd web && npx vitest run`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cd web && npx vitest run && npx tsc -b --noEmit && npm run build`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(web): merge request list, creation, review threads, merge widget and score breakdown`.

### Task 10: End-to-end review flow, docs, live check

**Files:**
- Create: `crates/gg-server/tests/review_flow.rs`, `docs/reviewing.md`.
- Modify: `docs/dev.md`, `docs/scoring.md` (link to where scores appear).

- [ ] **Step 1: Failing test** `review_flow` (`both_backends!`):
  1. alice pushes `main` with a Rust file;
  2. bob (developer) pushes `feature/login` adding a function with branches;
  3. bob opens an MR;
  4. alice comments inline with a suggestion;
  5. bob applies it;
  6. alice approves;
  7. the preview score becomes ready;
  8. alice squash-merges.

  Asserts:
  - the final points equal the preview of the same head;
  - `main` has the squash commit authored by bob;
  - one final row exists;
  - a clone of `main` contains the suggestion;
  - `git fsck --strict` is clean.
- [ ] **Step 2: Run** `cargo test -p gg-server --test review_flow`. Expected: PASS only once everything above is in place. If it fails, fix the cause (systematic-debugging), not the test.
- [ ] **Step 3: Write the docs.**
  - `docs/reviewing.md` (players):
    - opening MRs;
    - approvals and why new pushes make them stale;
    - merge methods;
    - what the score preview means;
    - why direct pushes earn nothing.
  - `docs/dev.md`: the API routes table and the R1–R10 notes for operators.
- [ ] **Step 4: Live check.**
  1. Rebuild the web app and restart the dev server (stop task `bbdprl6gd` first).
  2. Seed a repository with two branches.
  3. Use Playwright screenshots at 1440×900 to confirm the following, and fix what isn't:
     - the tree, blob, commit diff (unified and split), MR overview, changes with an inline thread, and score tab render;
     - plain mode strips the textures;
     - the diff column is ≥ 70 % of the width.
- [ ] **Step 5: Run** `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cd web && npx vitest run && npx tsc -b --noEmit`. Expected: all PASS, 0 warnings.
- [ ] **Step 6: Commit** `test(server): end-to-end review flow; docs: reviewing guide and code/MR API`.

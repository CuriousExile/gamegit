# Milestone 3 — Native Git Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `gg-git`, a native Rust git implementation (object storage, packs, refs, smart-HTTP upload-pack v2+v0 and receive-pack) that serves clones and pushes with no `git` binary on the server, passes the same conformance suite as the git-binary backend, adds tree diff, rename detection, three-way merge and repacking, and becomes the default `git_mode`.

**Architecture:** `gg-git` is a synchronous library over `std::io::{Read, Write}` and the filesystem, laid out exactly like a git bare repository so both modes can serve the same data directory. `NativeBackend` adapts it to the async `GitBackend` trait with `spawn_blocking`, `tokio_util::io::SyncIoBridge` for request bodies and a `tokio::io::duplex` pipe for streamed responses. The server's integration suite is parameterised so every git-over-HTTP test runs against both backends.

**Tech Stack:** Rust 2024, `sha1` 0.11, `flate2` 1 (pure-Rust miniz_oxide backend), `crc32fast` 1, `similar` 3 (line diff for merges), tokio + tokio-util, real `git` client (tests only).

**Spec:** `docs/superpowers/specs/2026-11-27-gamegit-design.md` (§4 is binding; §4.1 lists the conformance scenarios, §4.2 the native scope).

## Global Constraints

- No `git` binary is spawned by `gg-git` or `NativeBackend`; tests may use the real git client to drive and verify it.
- On-disk layout is git's own (`HEAD`, `config` with `bare = true`, `objects/xx/…` zlib loose objects, `objects/pack/pack-<sha>.{pack,idx}` with idx v2, `refs/…`, `packed-refs`): a repository written by one mode must be readable and `git fsck --strict` clean in the other.
- Object format: SHA-1 only (spec §4.2); `ObjectId` stays `gg_backend::ObjectId`.
- Ref updates are compare-and-swap through `<ref>.lock` files created with `O_EXCL` and renamed into place; a lock that exists means "busy", never "steal".
- No input from the network may panic the server or allocate unbounded memory: object sizes, delta sizes and pkt-line lengths are validated before allocation; blobs are streamed to disk during index-pack.
- Platforms: Linux and macOS (positioned reads via `std::os::unix::fs::FileExt` are allowed).
- Commits: Conventional Commits, one per task minimum, body says *why*; end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **Repositories written by real git** (packed with deltas by `git gc --aggressive`, `packed-refs`, annotated tags, symbolic HEAD) → the native backend reads, clones and fetches them correctly. (Task 2 test `reads_repo_packed_by_git_gc`, Task 8 `native_serves_repo_written_by_git_binary`.)
2. **Two pushes racing on one ref** → exactly one wins; the other gets `ng <ref> …` and the ref is never torn or lost. (Task 3 test `cas_rejects_stale_old_value` and `lock_held_means_busy`, Task 8 `concurrent_pushes_same_ref_one_wins` on both backends.)
3. **Client disconnects mid-push** → no partial pack becomes visible, no ref changes, temp files are removed. (Task 5 test `truncated_pack_leaves_no_trace`.)
4. **Corrupt or hostile packs** (bad trailer checksum, delta copy out of bounds, declared size 2^60, unknown object type, REF delta to a missing base) → rejected with an error, no panic, memory bounded. (Task 5 test `hostile_packs_are_rejected`, Task 2 `delta_out_of_bounds_is_error`.)
5. **Invalid ref names** (`refs/heads/../x`, `refs/heads/a.lock`, `refs/heads/a..b`, control characters, `@{`, trailing `/` or `.`) → rejected by receive-pack per `git check-ref-format` rules. (Task 3 test `ref_name_rules`.)

---

## File Structure

```
crates/gg-git/Cargo.toml
crates/gg-git/src/lib.rs            pub API, NativeBackend (GitBackend impl)
crates/gg-git/src/object.rs         ObjectKind, hashing, Commit/Tree/Tag parse + serialize
crates/gg-git/src/loose.rs          loose object read/write
crates/gg-git/src/pack/mod.rs       Pack (read), PackIndex (idx v2 read/write)
crates/gg-git/src/pack/delta.rs     apply_delta, create_delta
crates/gg-git/src/pack/write.rs     PackWriter (streaming pack v2 output)
crates/gg-git/src/odb.rs            ObjectDb: loose + packs, delta base cache
crates/gg-git/src/refs.rs           RefStore: loose + packed-refs, symrefs, CAS transactions, name rules
crates/gg-git/src/repo.rs           Repository: init_bare, open, odb + refs
crates/gg-git/src/pktline.rs        pkt-line + side-band encoding/decoding
crates/gg-git/src/index_pack.rs     incoming pack → .pack/.idx (delta resolution, thin completion)
crates/gg-git/src/walk.rs           reachability: objects(wants) − objects(haves), shallow/deepen
crates/gg-git/src/upload_pack.rs    protocol v2 (ls-refs, fetch) and v0 (multi_ack_detailed)
crates/gg-git/src/receive_pack.rs   advertisement, commands, report-status
crates/gg-git/src/diff.rs           tree diff + rename detection
crates/gg-git/src/merge.rs          merge-base, three-way tree merge, diff3 content merge
crates/gg-git/src/maintain.rs       repack (all objects → one deltified pack)
crates/gg-git/tests/interop.rs      native ↔ real git interoperability
crates/gg-backend/src/lib.rs        + trait methods for diff/merge/maintain (Task 11/12)
crates/gg-gitcli/src/lib.rs         + gitcli implementations of the new trait methods
crates/gg-server/tests/common/mod.rs   TestServer parameterised by GitMode
crates/gg-server/tests/git_http.rs     every test generated for both backends
crates/gg-server/src/state.rs, config.rs, gamegit.example.toml   native mode wiring, default
```

---

### Task 1: Object model and loose objects

**Files:** Create `crates/gg-git/{Cargo.toml,src/lib.rs,src/object.rs,src/loose.rs}`.

**Interfaces — Produces:**
- `pub enum ObjectKind { Commit, Tree, Blob, Tag }` with `as_str()`, `from_str`, pack type codes `1..=4`.
- `pub fn hash_object(kind: ObjectKind, data: &[u8]) -> ObjectId` (SHA-1 of `"<kind> <len>\0" + data`).
- `pub struct TreeEntry { pub mode: u32, pub name: Vec<u8>, pub oid: ObjectId }`; `pub fn parse_tree(data: &[u8]) -> Result<Vec<TreeEntry>, GitError>`; `pub fn write_tree(entries: &[TreeEntry]) -> Vec<u8>` (sorted in git order: names compared as if directories end in `/`).
- `pub struct Commit { pub tree: ObjectId, pub parents: Vec<ObjectId>, pub author: Vec<u8>, pub committer: Vec<u8>, pub extra: Vec<(Vec<u8>, Vec<u8>)>, pub message: Vec<u8> }`; `parse_commit` / `write_commit` round-trip byte-exactly (extra headers such as `gpgsig`, `encoding`, `mergetag` preserved, including continuation lines).
- `pub struct Tag { pub object: ObjectId, pub kind: ObjectKind, pub name: Vec<u8>, pub tagger: Option<Vec<u8>>, pub message: Vec<u8> }`; `parse_tag`.
- `pub struct Loose { dir: PathBuf }`: `read(&self, oid) -> Result<Option<(ObjectKind, Vec<u8>)>, GitError>`, `contains`, `write(&self, kind, data) -> Result<ObjectId, GitError>` (temp file in `objects/` + rename; no-op if present; files `0444`).
- Limits: `pub const MAX_OBJECT_SIZE: u64 = 2 << 30` (2 GiB); sizes above are `GitError::Protocol`.

- [ ] **Step 1: Failing tests** (`object.rs`, `loose.rs`): `hash_matches_git` (`hash_object(Blob, b"hello")` = `b6fc4c620b67d95f953a5c1c1230aaab5db5a1b0`, empty tree = `4b825dc642cb6eb9a060e54bf8d69288fbee4904`); `tree_roundtrip_and_git_order` (entries `a.txt`, `a` (dir, mode 040000), `a-b` sort as `a-b`, `a.txt`, `a`); `commit_roundtrip_preserves_gpgsig_and_message_bytes`; `tag_parse`; `loose_write_is_readable_by_git` (write a blob natively, `git cat-file -p <oid>` in that repo prints it); `loose_reads_git_written_objects` (`git hash-object -w`); `oversized_header_is_rejected` (loose object header claiming 2^40 bytes → error without allocating).
- [ ] **Step 2: Run** `cargo test -p gg-git` — Expected: FAIL (crate items missing).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-git` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): object model and loose object storage`.

### Task 2: Packs — index v2, reading, deltas, object database

**Files:** Create `src/pack/{mod.rs,delta.rs}`, `src/odb.rs`.

**Interfaces — Produces:**
- `pub struct PackIndex` (`open(path)`, `lookup(&ObjectId) -> Option<u64>`, `iter() -> impl Iterator<Item = (ObjectId, u64, u32 /*crc*/)>`, `pub fn write_index(path, entries: &mut [(ObjectId, u64, u32)], pack_checksum: [u8; 20]) -> io::Result<()>`; supports 64-bit offsets).
- `pub struct Pack` (`open(pack_path, idx_path)`, `read_at(offset, &ObjectDb) -> Result<(ObjectKind, Vec<u8>), GitError>` resolving OFS and REF deltas, max delta chain depth 4096).
- `pub fn apply_delta(base: &[u8], delta: &[u8]) -> Result<Vec<u8>, GitError>` (validates base size, result size ≤ `MAX_OBJECT_SIZE`, every copy within base, exact result length).
- `pub struct ObjectDb` (`open(objects_dir)`, `read(&ObjectId) -> Result<Option<(ObjectKind, Vec<u8>)>, GitError>`, `kind_and_size`, `contains`, `write_loose(kind, data) -> ObjectId`, `add_pack(pack_path)`, `reload()`): packs are re-scanned when a lookup misses (another process may have added one); a bounded delta-base cache (64 MiB).

- [ ] **Step 1: Failing tests:** `apply_delta_copy_and_insert` (hand-built delta), `delta_out_of_bounds_is_error`, `delta_size_mismatch_is_error`; `reads_repo_packed_by_git_gc` (make a repo with 40 commits of a growing file, `git gc --aggressive`, then every object from `git rev-list --objects --all` reads natively with the same hash); `reads_64bit_offset_index` (index written by `write_index` with a fabricated large offset round-trips through `lookup`); `pack_rescan_finds_new_pack`.
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-git` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): pack index v2, pack reading with delta resolution, object database`.

### Task 3: Refs and repository layout

**Files:** Create `src/refs.rs`, `src/repo.rs`.

**Interfaces — Produces:**
- `pub fn check_ref_name(name: &str) -> bool` — git `check-ref-format` rules: starts with `refs/`, no component starting with `.` or ending in `.lock`, no `..`, no ASCII control / space / `~^:?*[\`, no `@{`, not ending in `/` or `.`, no `//`.
- `pub struct RefStore` (`list() -> Vec<RefEntry>` sorted (loose overrides packed), `read(name) -> Option<ObjectId>`, `head_target() -> Option<String>` (symref), `set_head(branch)`, `peeled(name)` from packed-refs `^` lines).
- `pub struct RefUpdate { name, old: Option<ObjectId> /* None = must not exist */, new: Option<ObjectId> /* None = delete */ }` (re-uses `gg_backend::RefUpdate`).
- `pub fn transaction(&self, updates: &[RefUpdate], atomic: bool) -> Vec<Result<(), RefError>>` — locks every ref (`O_EXCL` `<path>.lock`), verifies old values, writes, renames; on `atomic` any failure aborts all; deletes of packed refs rewrite `packed-refs` under `packed-refs.lock`; empty parent directories are removed after deletes. `pub enum RefError { Stale, Busy, Invalid, Io(String) }`.
- `pub struct Repository { pub path, pub odb: ObjectDb, pub refs: RefStore }` with `init_bare(path, default_branch)` (refuses existing path; writes `HEAD`, `config` (`repositoryformatversion = 0`, `bare = true`), `description`, `objects/{info,pack}`, `refs/{heads,tags}`) and `open(path)` (`GitError::NotFound` without `objects/`).

- [ ] **Step 1: Failing tests:** `ref_name_rules` (accepts `refs/heads/main`, `refs/heads/feature/x-1`, `refs/tags/v1.0`; rejects the Review Focus list); `init_is_valid_for_git` (`git --git-dir <p> fsck --strict` and `git symbolic-ref HEAD` = `refs/heads/trunk`); `list_merges_loose_and_packed` (git-written `packed-refs` + a newer loose ref); `cas_rejects_stale_old_value`; `lock_held_means_busy` (pre-created `.lock` → `Busy`, lock left untouched); `atomic_transaction_is_all_or_nothing`; `delete_packed_ref` (ref only in `packed-refs` disappears, others stay, `git show-ref` agrees).
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-git` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): refs with compare-and-swap transactions and bare repository layout`.

### Task 4: pkt-line, object walk and pack writer

**Files:** Create `src/pktline.rs`, `src/walk.rs`, `src/pack/write.rs`.

**Interfaces — Produces:**
- `pktline`: `enum Pkt { Data(Vec<u8>), Flush, Delim, ResponseEnd }`, `read_pkt(&mut impl Read) -> Result<Option<Pkt>, GitError>` (length validated, max 65520), `write_data`, `write_flush`, `write_delim`, `struct SideBand<W>` (`band 1` data, `2` progress, `3` error; chunks ≤ 65515 bytes).
- `walk`: `pub fn objects_to_send(odb, wants: &[ObjectId], haves: &[ObjectId], shallow: &ShallowSpec) -> Result<WalkResult, GitError>` where `ShallowSpec { depth: Option<u32>, client_shallow: Vec<ObjectId> }` and `WalkResult { objects: Vec<(ObjectId, ObjectKind)>, new_shallow: Vec<ObjectId>, new_unshallow: Vec<ObjectId> }`; commits marked uninteresting from haves (and their trees, recursively) are excluded; order: commits (date order), then trees and blobs in traversal order; annotated tags are followed to their target.
- `pack::write`: `pub struct PackWriter<W: Write>` (`new(w, count)`, `add(kind, &data)`, `add_delta(base_offset_or_oid, &delta)`, `finish() -> [u8; 20]`), writes pack v2 header, zlib entries, SHA-1 trailer.

- [ ] **Step 1: Failing tests:** `pkt_roundtrip_and_limits` (oversized length `ffff` → error, `0000`/`0001`/`0002` decoded); `walk_excludes_haves` (repo with main 5 commits, branch 2 more; wants=branch tip, haves=main tip → exactly the 2 commits plus their new trees/blobs); `walk_depth_one_marks_shallow`; `written_pack_passes_git_index_pack` (pack of every object in a git repo, `git index-pack --stdin` in a fresh repo succeeds and `git fsck` is clean).
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-git` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): pkt-line codec, reachability walk and pack writer`.

### Task 5: Index-pack — receiving packs safely

**Files:** Create `src/index_pack.rs`.

**Interfaces — Produces:** `pub fn index_pack(repo: &Repository, input: &mut impl Read) -> Result<Option<PathBuf>, GitError>` — streams the incoming pack to `objects/pack/tmp_pack_<random>` while parsing (sizes validated before allocation; whole-object inflate only for non-blob objects and deltas; blobs inflated incrementally for hashing), verifies the trailer, resolves OFS/REF deltas (REF bases may come from the existing object database: *thin-pack completion* appends those bases as full objects, rewrites the object count and trailer), writes `pack-<sha>.idx` then renames `.pack` and `.idx` into place (idx last-but-visible ordering: pack first, then idx), and registers the pack in the odb. An empty input (delete-only push) returns `Ok(None)`. Any error removes the temp files.

- [ ] **Step 1: Failing tests:** `indexes_pack_from_git_pack_objects` (output of `git pack-objects --stdout` for a repo with deltas → every object readable natively); `thin_pack_is_completed` (`git pack-objects --thin --stdout` with a base present only in the receiving repo → resulting pack self-contained: `git verify-pack` passes); `truncated_pack_leaves_no_trace` (cut the stream in half → error, no files left in `objects/pack/`); `hostile_packs_are_rejected` (bad trailer, delta copy beyond base, declared size 2^60, object type 5, REF delta to unknown base → each `Err`, no panic, no files left).
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-git` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): streaming index-pack with delta resolution and thin-pack completion`.

### Task 6: upload-pack (protocol v2 and v0)

**Files:** Create `src/upload_pack.rs`.

**Interfaces — Produces:**
- `pub fn advertise_upload(repo, protocol: Option<&str>, out: &mut impl Write)` — v2 (`version 2`, `agent=gamegit/<version>`, `ls-refs=unborn`, `fetch=shallow`, `server-option`, `object-format=sha1`) when `protocol` contains `version=2`, otherwise the v0 ref list with capabilities `multi_ack_detailed no-done side-band-64k ofs-delta shallow deepen-since deepen-not no-progress include-tag symref=HEAD:<target> object-format=sha1 agent=…` (empty repo: `capabilities^{}` line).
- `pub fn serve_upload(repo, protocol: Option<&str>, input: &mut impl Read, out: &mut impl Write) -> Result<(), GitError>` — v2 commands `ls-refs` (`symrefs`, `peel`, `ref-prefix`, `unborn`) and `fetch` (`want`, `have`, `done`, `thin-pack`, `no-progress`, `include-tag`, `ofs-delta`, `shallow`, `deepen`; sections `acknowledgments`, `shallow-info`, `packfile` with side-band); v0 stateless-rpc negotiation with `multi_ack_detailed`/`no-done` (`ACK <oid> common`, `ACK <oid> ready`, `NAK`, final `ACK`), shallow/deepen lines; wants must be advertised tips (or reachable tag targets); other wants → `ERR` packet.

- [ ] **Step 1: Failing tests** (drive the function with byte transcripts captured from a real git client against `git upload-pack --stateless-rpc` and compare semantics, not bytes): `v2_ls_refs_lists_symref_and_peeled_tags`; `v2_fetch_full_clone_pack_is_valid` (pack section passes `git index-pack`); `v2_fetch_incremental_sends_only_new_objects`; `v0_negotiation_acks_common_and_sends_pack`; `unadvertised_want_is_error`.
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-git` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): upload-pack for protocol v2 and v0`.

### Task 7: receive-pack

**Files:** Create `src/receive_pack.rs`.

**Interfaces — Produces:**
- `pub fn advertise_receive(repo, out)` — v0 ref list with `report-status report-status-v2 delete-refs side-band-64k quiet atomic ofs-delta object-format=sha1 agent=…` (empty repo: `capabilities^{}`).
- `pub fn serve_receive(repo, input, out) -> Result<Vec<gg_backend::RefUpdate>, GitError>` — parses commands (`<old> <new> <ref>`, first with capabilities), runs `index_pack` when any command creates/updates, checks connectivity (every new tip's commits, trees and blobs reachable within the odb — `ng <ref> missing necessary objects` otherwise), validates names (`ng <ref> funny refname`), applies the ref transaction (atomic if requested), reports `unpack ok|<error>` and `ok <ref>` / `ng <ref> <reason>` (inside side-band 1 when negotiated), returns the applied updates. Fast-forward checks are not enforced (git's default for bare repositories); policy is the server's job (spec §4.3).

- [ ] **Step 1: Failing tests:** `push_creates_branch_and_reports_ok`; `delete_only_push_needs_no_pack`; `atomic_push_failure_changes_nothing` (one command with stale old value + `atomic` → all `ng`, no ref changed); `funny_refname_is_rejected`; `missing_objects_are_rejected` (command pointing at an oid not in the pack).
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p gg-git` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): receive-pack with report-status, atomic and delete-refs`.

### Task 8: NativeBackend and the shared conformance suite

**Files:** Modify `crates/gg-git/src/lib.rs` (`NativeBackend`), `crates/gg-server/{Cargo.toml,src/state.rs}`, `crates/gg-server/tests/{common/mod.rs,git_http.rs}`; create `crates/gg-git/tests/interop.rs`.

**Interfaces — Produces:** `pub struct NativeBackend;` implementing `GitBackend` (`init_bare`, `list_refs`, `advertise`, `serve`) with `spawn_blocking` + `SyncIoBridge` + `tokio::io::duplex(64 KiB)`; errors after the response started are reported in-band (side-band 3 / `ERR`). `TestServer::start_mode(pool, GitMode)`; macro `both_backends! { async fn name(server) { … } }` generating `#[sqlx::test] name_git_binary` and `name_native`.

- [ ] **Step 1: Failing tests:** convert every existing test in `git_http.rs` to `both_backends!`; add (both backends) `fetch_incremental`, `force_push_rewrites_branch`, `delete_branch_by_push`, `annotated_tags_clone_and_peel`, `shallow_clone_then_deepen` (`--depth 1`, then `git fetch --deepen 2`), `atomic_push`, `large_binary_file` (the 50 MB test), `concurrent_pushes_same_ref_one_wins`; `interop.rs`: `native_serves_repo_written_by_git_binary` and `git_binary_serves_repo_written_natively` (same data dir, switch backends between operations, `git fsck --strict` clean).
- [ ] **Step 2: Run** `DATABASE_URL=… cargo test -p gg-server --test git_http` — Expected: every `_native` test FAILS (backend unimplemented), `_git_binary` tests PASS.
- [ ] **Step 3: Implement** `NativeBackend`; `state.rs` builds it for `GitMode::Native`.
- [ ] **Step 4: Run** `cargo test --workspace` — Expected: PASS for both backends.
- [ ] **Step 5: Commit** `feat(git): native backend passing the shared smart-HTTP conformance suite`.

### Task 9: Delta compression and repacking

**Files:** Modify `src/pack/{delta.rs,write.rs}`, `src/upload_pack.rs`; create `src/maintain.rs`; add `maintain` to `GitBackend` (gitcli: `git gc --quiet`).

**Interfaces — Produces:**
- `pub fn create_delta(base: &[u8], target: &[u8]) -> Option<Vec<u8>>` (16-byte-block rolling index of the base, greedy longest match, `None` when the delta is not smaller than ~half the target).
- Pack generation chooses deltas within a window of 10 objects of the same kind sorted by (type, path name hash, size desc), max depth 50, and reuses existing on-disk deltas when the base is also sent (`ofs-delta` when negotiated, else REF).
- `pub fn repack(repo: &Repository) -> Result<RepackStats, GitError>` — writes all objects (loose and packed, reachable or not) into one deltified pack, then deletes the old packs and the loose objects it contains. `GitBackend::maintain(repo)`.

- [ ] **Step 1: Failing tests:** `delta_roundtrip_property` (random edits of random buffers: `apply_delta(base, create_delta(base, t)) == t` for 200 cases); `clone_pack_is_smaller_with_deltas` (repo of 50 revisions of a 20 KB file: pack bytes < 25 % of undeltified); `repack_preserves_every_object_and_git_fsck_passes`; `repack_keeps_unreachable_objects`.
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): delta compression in generated packs and repacking`.

### Task 10: Tree diff and rename detection

**Files:** Create `src/diff.rs`; extend `gg-backend` trait and `gg-gitcli`.

**Interfaces — Produces (on `GitBackend`, both backends):**
- `async fn merge_base(&self, repo, a: ObjectId, b: ObjectId) -> Result<Option<ObjectId>, GitError>` (best common ancestor; ties broken by commit date then oid).
- `async fn diff_trees(&self, repo, old: Option<ObjectId> /* commit or tree */, new: ObjectId, renames: bool) -> Result<Vec<TreeChange>, GitError>` with `pub struct TreeChange { pub path: String, pub old_path: Option<String>, pub old: Option<(u32, ObjectId)>, pub new: Option<(u32, ObjectId)>, pub similarity: Option<u8> }`, sorted by path. Renames: exact-oid matches first, then content similarity ≥ 50 % (git's default `-M`), pairing best-first.
- `async fn read_blob(&self, repo, oid) -> Result<Vec<u8>, GitError>`.
- Inherent gitcli `changed_files`/`merge_base` from milestone 2 now delegate to these.

- [ ] **Step 1: Failing tests** (in `gg-git` and a conformance test run against both backends): `diff_add_modify_delete_and_mode_change`; `exact_rename_detected`; `similar_rename_detected` (95 % same content); `dissimilar_is_delete_plus_add`; `merge_base_criss_cross_is_deterministic`; conformance: both backends return identical `TreeChange` lists for a scripted history of 10 commits.
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): tree diff with rename detection and merge-base on both backends`.

### Task 11: Three-way merge

**Files:** Create `src/merge.rs`; extend `gg-backend` trait and `gg-gitcli` (`git merge-tree --write-tree`, git ≥ 2.38).

**Interfaces — Produces (on `GitBackend`):**
- `async fn merge_trees(&self, repo, base: Option<ObjectId>, ours: ObjectId, theirs: ObjectId) -> Result<MergeOutcome, GitError>` where `pub enum MergeOutcome { Clean(ObjectId /* tree */), Conflicts(Vec<String> /* paths */) }`. Tree-level rules: changed on one side only → that side; same change both sides → it; both changed a blob → line-based diff3 (via `similar`) — clean hunks merge, overlapping different hunks conflict; delete/modify, add/add with different content, mode conflicts and file/directory conflicts → conflict. Renames are not followed (documented; MRs touching renamed files on both sides conflict).
- `async fn commit_tree(&self, repo, tree, parents: &[ObjectId], author: &Signature, committer: &Signature, message: &str) -> Result<ObjectId, GitError>` and `async fn update_ref(&self, repo, name, old: Option<ObjectId>, new: ObjectId) -> Result<(), GitError>` (CAS).

- [ ] **Step 1: Failing tests:** `disjoint_changes_merge_clean`; `same_change_both_sides_is_clean`; `non_overlapping_hunks_in_one_file_merge`; `overlapping_hunks_conflict`; `delete_modify_conflicts`; conformance (both backends): for 6 scripted scenarios, `Clean` trees are identical to `git merge-tree --write-tree` and conflict path sets are equal; `commit_tree_and_update_ref_create_merge_commit` (resulting history passes `git fsck`).
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(git): three-way tree merge, commit creation and CAS ref updates on both backends`.

### Task 12: Native by default and wrap-up

**Files:** Modify `crates/gg-server/src/config.rs` (default `Native`), `gamegit.example.toml`, `docs/dev.md`, `crates/gg-server/src/main.rs` (`gamegit admin repack --config … [--repo project/name]`).

- [ ] **Step 1: Failing test:** `config.rs` `git_mode_defaults_to_native`; `admin_repack_runs` (CLI against a temp data dir created by the test server).
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement**; document both modes and switching between them in `docs/dev.md`.
- [ ] **Step 4: Run** `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `(cd web && npx vitest run && npx tsc -b)` — Expected: clean / PASS; live check: run the dev server in native mode, clone and push a repo with the real git client.
- [ ] **Step 5: Commit** `feat(server): native git mode by default; docs: running and switching git modes`.

# Gamegit

A self-hosted git platform where developers are players. Issues are **quests** with gold
bounties, every merged merge request earns **XP** from a deterministic scoring engine, and gold
buys real rewards in the **shop**. All of it is wrapped in a procedurally generated pixel-art
guild hall.

- **Fair scoring:** points measure the functionality a change adds. Reformatting, comments,
  renames and moves earn exactly 0, and every point comes with a reason.
- **Own git:** a native Rust implementation of git storage and the smart-HTTP protocol, with
  an optional mode that delegates to the `git` binary.
- **Offline by design:** one binary plus PostgreSQL. No Docker, no CDN, no internet at
  runtime.

Rust backend, React + TypeScript frontend, Apache 2.0.

## Quickstart

Needs Rust, PostgreSQL 17, Node.js 22+ and `git`.

```sh
cp gamegit.example.toml gamegit.toml
createdb gamegit
(cd web && npm install && npm run build)
cargo run -p gg-server -- migrate --config gamegit.toml
cargo run -p gg-server -- admin create-user --config gamegit.toml \
    --username root --email root@example.test --password 'change-me-please' --admin
cargo run -p gg-server -- serve --config gamegit.toml   # http://127.0.0.1:3000
```

## Documentation

| For | Read |
|---|---|
| Players | [scoring](docs/scoring.md) · [quests, gold and XP](docs/quests.md) · [reviewing](docs/reviewing.md) · [people and search](docs/people.md) |
| Admins | [running the economy](docs/economy.md) |
| Contributors | [development setup](docs/dev.md) · [API](docs/api.md) · [design](docs/design.md) · [vision](docs/vision.md) |

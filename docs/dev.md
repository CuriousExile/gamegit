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
    --username admin --email admin@example.test --password 'change-me-please' --admin
cargo run -p gg-server -- serve --config gamegit.toml
```

For UI work, run the server and `cd web && npm run dev`; Vite proxies `/api` and git URLs to
`127.0.0.1:3000` (change `backend` in `web/vite.config.ts` if your server listens elsewhere).
Alternatively set `web_dir = "./web/dist"` in the config to serve the built UI from disk.

Git over HTTP: `git clone http://<user>@host:port/<project>/<repo>.git`; use your password or a
personal access token (Tokens page) when git asks.

## Checks

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && npx vitest run && npx tsc -b)
```

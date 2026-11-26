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

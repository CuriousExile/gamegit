-- Org chart and monthly allowances (milestone 5).

ALTER TABLE users
    ADD COLUMN manager_id BIGINT NULL REFERENCES users(id) ON DELETE SET NULL,
    -- Set by an admin; directory sync (milestone 7) must not overwrite it.
    ADD COLUMN manager_manual BOOLEAN NOT NULL DEFAULT false,
    ADD CONSTRAINT users_not_own_manager CHECK (manager_id IS NULL OR manager_id <> id);
CREATE INDEX users_manager ON users (manager_id) WHERE manager_id IS NOT NULL;

CREATE TABLE allowance_grants (
    id         BIGSERIAL PRIMARY KEY,
    user_id    BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    period     TEXT NOT NULL CHECK (period ~ '^[0-9]{4}-[0-9]{2}$'),
    reports    INT NOT NULL CHECK (reports >= 0),
    amount     BIGINT NOT NULL DEFAULT 0 CHECK (amount >= 0),
    txn_id     BIGINT NULL REFERENCES ledger_txns(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, period)
);

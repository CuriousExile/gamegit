-- Shop (milestone 5).

CREATE TABLE shop_items (
    id             BIGSERIAL PRIMARY KEY,
    name           TEXT NOT NULL,
    description    TEXT NOT NULL DEFAULT '',
    -- 12 rows of 12 palette characters (R16).
    icon           TEXT[] NOT NULL CHECK (cardinality(icon) = 12),
    price          BIGINT NOT NULL CHECK (price > 0),
    stock          INT NULL CHECK (stock >= 0),
    per_user_limit INT NULL CHECK (per_user_limit >= 1),
    active         BOOLEAN NOT NULL DEFAULT true,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE purchases (
    id         BIGSERIAL PRIMARY KEY,
    item_id    BIGINT NOT NULL REFERENCES shop_items(id),
    user_id    BIGINT NOT NULL REFERENCES users(id),
    price      BIGINT NOT NULL CHECK (price > 0),
    state      TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','fulfilled','refunded')),
    note       TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    decided_at TIMESTAMPTZ NULL,
    decided_by BIGINT NULL REFERENCES users(id)
);
CREATE INDEX purchases_user ON purchases (user_id, id DESC);
CREATE INDEX purchases_state ON purchases (state, id);

ALTER TABLE ledger_txns ADD CONSTRAINT ledger_txns_purchase_fk
    FOREIGN KEY (purchase_id) REFERENCES purchases(id);

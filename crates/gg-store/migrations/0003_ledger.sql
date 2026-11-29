-- Gold ledger (milestone 5): double-entry, immutable, balanced per transaction.

CREATE TABLE accounts (
    id         BIGSERIAL PRIMARY KEY,
    kind       TEXT NOT NULL
        CHECK (kind IN ('mint','budget','escrow','wallet','shop_escrow','shop_spent')),
    -- A user for budget/wallet, an issue for escrow, NULL for system accounts.
    owner_id   BIGINT NULL,
    balance    BIGINT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((kind IN ('mint','shop_escrow','shop_spent')) = (owner_id IS NULL))
);
CREATE UNIQUE INDEX accounts_kind_owner ON accounts (kind, COALESCE(owner_id, 0));

CREATE TABLE ledger_txns (
    id              BIGSERIAL PRIMARY KEY,
    kind            TEXT NOT NULL CHECK (kind IN
        ('allowance','bounty','refund','payout','reversal','purchase','fulfil','shop_refund')),
    actor_id        BIGINT NULL REFERENCES users(id) ON DELETE SET NULL,
    issue_id        BIGINT NULL,
    mr_id           BIGINT NULL REFERENCES merge_requests(id) ON DELETE SET NULL,
    purchase_id     BIGINT NULL,
    reverses_txn_id BIGINT NULL UNIQUE REFERENCES ledger_txns(id),
    memo            TEXT NOT NULL DEFAULT '',
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX ledger_txns_mr ON ledger_txns (mr_id) WHERE mr_id IS NOT NULL;
CREATE INDEX ledger_txns_issue ON ledger_txns (issue_id) WHERE issue_id IS NOT NULL;

CREATE TABLE ledger_entries (
    id            BIGSERIAL PRIMARY KEY,
    txn_id        BIGINT NOT NULL REFERENCES ledger_txns(id),
    account_id    BIGINT NOT NULL REFERENCES accounts(id),
    amount        BIGINT NOT NULL CHECK (amount <> 0),
    balance_after BIGINT NOT NULL,
    UNIQUE (txn_id, account_id)
);
CREATE INDEX ledger_entries_account ON ledger_entries (account_id, txn_id DESC);

-- Entries never change; transactions only through ON DELETE SET NULL cascades.
CREATE FUNCTION ledger_immutable() RETURNS trigger AS $$
BEGIN
    IF TG_TABLE_NAME = 'ledger_txns' AND TG_OP = 'UPDATE' AND pg_trigger_depth() > 1 THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'the ledger is immutable';
END $$ LANGUAGE plpgsql;
CREATE TRIGGER ledger_entries_immutable BEFORE UPDATE OR DELETE ON ledger_entries
    FOR EACH ROW EXECUTE FUNCTION ledger_immutable();
CREATE TRIGGER ledger_txns_immutable BEFORE UPDATE OR DELETE ON ledger_txns
    FOR EACH ROW EXECUTE FUNCTION ledger_immutable();

-- Every transaction has at least two legs summing to zero (checked at commit).
CREATE FUNCTION ledger_txn_balanced() RETURNS trigger AS $$
DECLARE s BIGINT; n BIGINT;
BEGIN
    SELECT sum(amount), count(*) INTO s, n FROM ledger_entries WHERE txn_id = NEW.txn_id;
    IF s <> 0 OR n < 2 THEN
        RAISE EXCEPTION 'ledger transaction % is unbalanced', NEW.txn_id;
    END IF;
    RETURN NULL;
END $$ LANGUAGE plpgsql;
CREATE CONSTRAINT TRIGGER ledger_entries_balanced AFTER INSERT ON ledger_entries
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION ledger_txn_balanced();

-- Only the mint may be negative, and wallets during a reversal (second line of defence:
-- the store checks first). `gamegit.reversal` is set transaction-locally by the store.
CREATE FUNCTION accounts_no_overdraft() RETURNS trigger AS $$
BEGIN
    IF NEW.balance < 0 AND NEW.balance < OLD.balance AND NEW.kind <> 'mint'
       AND NOT (NEW.kind = 'wallet' AND current_setting('gamegit.reversal', true) = 'on') THEN
        RAISE EXCEPTION 'account % would be overdrawn', NEW.id;
    END IF;
    RETURN NEW;
END $$ LANGUAGE plpgsql;
CREATE TRIGGER accounts_no_overdraft BEFORE UPDATE ON accounts
    FOR EACH ROW EXECUTE FUNCTION accounts_no_overdraft();

-- A cached balance always equals the running balance of the account's newest entry.
CREATE FUNCTION accounts_balance_matches() RETURNS trigger AS $$
DECLARE b BIGINT;
BEGIN
    SELECT balance_after INTO b FROM ledger_entries
        WHERE account_id = NEW.id ORDER BY id DESC LIMIT 1;
    IF COALESCE(b, 0) <> (SELECT balance FROM accounts WHERE id = NEW.id) THEN
        RAISE EXCEPTION 'account % balance does not match its entries', NEW.id;
    END IF;
    RETURN NULL;
END $$ LANGUAGE plpgsql;
CREATE CONSTRAINT TRIGGER accounts_balance_matches AFTER UPDATE ON accounts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION accounts_balance_matches();

CREATE TABLE audit_events (
    id       BIGSERIAL PRIMARY KEY,
    actor_id BIGINT NULL REFERENCES users(id) ON DELETE SET NULL,
    action   TEXT NOT NULL,
    data     JSONB NOT NULL DEFAULT '{}',
    at       TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX audit_events_at ON audit_events (at DESC);

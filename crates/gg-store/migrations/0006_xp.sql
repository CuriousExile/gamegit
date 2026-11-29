-- XP and reversals (milestone 5).

CREATE TABLE xp_entries (
    id           BIGSERIAL PRIMARY KEY,
    user_id      BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    repo_id      BIGINT NULL REFERENCES repositories(id) ON DELETE SET NULL,
    mr_id        BIGINT NULL REFERENCES merge_requests(id) ON DELETE SET NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('author','review','reversal')),
    amount_milli BIGINT NOT NULL CHECK (amount_milli <> 0),
    -- When the work counted; a reversal copies the original's (R9).
    earned_at    TIMESTAMPTZ NOT NULL,
    reverses_id  BIGINT NULL UNIQUE REFERENCES xp_entries(id),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX xp_entries_repo ON xp_entries (repo_id, earned_at);
CREATE INDEX xp_entries_user ON xp_entries (user_id);
CREATE INDEX xp_entries_mr ON xp_entries (mr_id) WHERE mr_id IS NOT NULL;

-- XP is never edited: only ON DELETE SET NULL cascades may touch a row.
CREATE FUNCTION xp_immutable() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND pg_trigger_depth() > 1 THEN
        RETURN NEW;
    END IF;
    IF TG_OP = 'DELETE' AND pg_trigger_depth() > 1 THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'XP entries are immutable';
END $$ LANGUAGE plpgsql;
CREATE TRIGGER xp_entries_immutable BEFORE UPDATE OR DELETE ON xp_entries
    FOR EACH ROW EXECUTE FUNCTION xp_immutable();

CREATE TABLE reversals (
    original_mr_id  BIGINT NOT NULL UNIQUE REFERENCES merge_requests(id) ON DELETE CASCADE,
    reverting_mr_id BIGINT NULL REFERENCES merge_requests(id) ON DELETE SET NULL,
    commit_oid      TEXT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

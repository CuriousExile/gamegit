-- Merge requests, review threads, approvals and scores (milestone 4).

ALTER TABLE projects
    ADD COLUMN required_approvals INT NOT NULL DEFAULT 1
        CHECK (required_approvals BETWEEN 0 AND 10),
    ADD COLUMN merge_methods TEXT[] NOT NULL DEFAULT '{merge,squash,ff}'
        CHECK (cardinality(merge_methods) > 0 AND merge_methods <@ '{merge,squash,ff}'::TEXT[]);

ALTER TABLE repositories ADD COLUMN next_mr_number BIGINT NOT NULL DEFAULT 1;

CREATE TABLE merge_requests (
    id               BIGSERIAL PRIMARY KEY,
    repo_id          BIGINT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    number           BIGINT NOT NULL,
    title            TEXT NOT NULL,
    description      TEXT NOT NULL DEFAULT '',
    author_id        BIGINT NOT NULL REFERENCES users(id),
    source_branch    TEXT NOT NULL,
    target_branch    TEXT NOT NULL,
    head_oid         TEXT NOT NULL,
    base_oid         TEXT NULL,
    state            TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open','closed','merged')),
    merge_method     TEXT NULL CHECK (merge_method IN ('merge','squash','ff','push')),
    merged_by        BIGINT NULL REFERENCES users(id),
    merged_at        TIMESTAMPTZ NULL,
    merge_commit_oid TEXT NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    closed_at        TIMESTAMPTZ NULL,
    UNIQUE (repo_id, number)
);
CREATE UNIQUE INDEX merge_requests_one_open_per_pair
    ON merge_requests (repo_id, source_branch, target_branch) WHERE state = 'open';
CREATE INDEX merge_requests_open_branches
    ON merge_requests (repo_id, state, source_branch, target_branch);

CREATE TABLE mr_comments (
    id                     BIGSERIAL PRIMARY KEY,
    mr_id                  BIGINT NOT NULL REFERENCES merge_requests(id) ON DELETE CASCADE,
    author_id              BIGINT NOT NULL REFERENCES users(id),
    parent_id              BIGINT NULL REFERENCES mr_comments(id) ON DELETE CASCADE,
    body                   TEXT NOT NULL,
    path                   TEXT NULL,
    side                   TEXT NULL CHECK (side IN ('old','new')),
    line                   INT NULL,
    line_start             INT NULL,
    commit_oid             TEXT NULL,
    context                TEXT NULL,
    resolved               BOOLEAN NOT NULL DEFAULT false,
    suggestion_applied_oid TEXT NULL,
    created_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    edited_at              TIMESTAMPTZ NULL,
    deleted                BOOLEAN NOT NULL DEFAULT false
);
CREATE INDEX mr_comments_mr ON mr_comments (mr_id, id);

CREATE TABLE mr_approvals (
    mr_id      BIGINT NOT NULL REFERENCES merge_requests(id) ON DELETE CASCADE,
    user_id    BIGINT NOT NULL REFERENCES users(id),
    head_oid   TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (mr_id, user_id)
);

CREATE TABLE mr_scores (
    id             BIGSERIAL PRIMARY KEY,
    mr_id          BIGINT NOT NULL REFERENCES merge_requests(id) ON DELETE CASCADE,
    base_oid       TEXT NOT NULL,
    head_oid       TEXT NOT NULL,
    scorer_version INT NOT NULL,
    status         TEXT NOT NULL CHECK (status IN ('pending','ready','failed','too_large')),
    report         JSONB NULL,
    total_milli    BIGINT NULL,
    is_final       BOOLEAN NOT NULL DEFAULT false,
    error          TEXT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (mr_id, base_oid, head_oid, scorer_version, is_final)
);
CREATE UNIQUE INDEX mr_scores_one_final ON mr_scores (mr_id) WHERE is_final;

-- Final scores can never change (no overrides): reject updates and deletes of final rows.
CREATE FUNCTION mr_scores_final_immutable() RETURNS trigger AS $$
BEGIN
    -- Deletes cascading from a removed merge request or repository (trigger depth > 1) pass.
    IF OLD.is_final AND (TG_OP = 'UPDATE' OR pg_trigger_depth() <= 1) THEN
        RAISE EXCEPTION 'final scores are immutable';
    END IF;
    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END $$ LANGUAGE plpgsql;
CREATE TRIGGER mr_scores_final_immutable BEFORE UPDATE OR DELETE ON mr_scores
    FOR EACH ROW EXECUTE FUNCTION mr_scores_final_immutable();

CREATE TABLE score_history (
    id        BIGSERIAL PRIMARY KEY,
    repo_id   BIGINT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    author_id BIGINT NOT NULL REFERENCES users(id),
    mr_id     BIGINT NOT NULL REFERENCES merge_requests(id) ON DELETE CASCADE,
    group_key TEXT NOT NULL,
    raw_milli BIGINT NOT NULL,
    merged_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX score_history_lookup ON score_history (repo_id, author_id, merged_at);

CREATE TABLE shape_events (
    id      BIGSERIAL PRIMARY KEY,
    repo_id BIGINT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    mr_id   BIGINT NOT NULL REFERENCES merge_requests(id) ON DELETE CASCADE,
    shape   BYTEA NOT NULL CHECK (length(shape) = 16),
    kind    TEXT NOT NULL CHECK (kind IN ('added','removed')),
    at      TIMESTAMPTZ NOT NULL
);
CREATE INDEX shape_events_lookup ON shape_events (repo_id, at);

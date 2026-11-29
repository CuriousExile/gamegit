-- Quests: project issues with labels, milestones, comments and events (milestone 5).

ALTER TABLE projects
    ADD COLUMN next_issue_number BIGINT NOT NULL DEFAULT 1,
    ADD COLUMN reviewer_share_permille INT NOT NULL DEFAULT 100
        CHECK (reviewer_share_permille BETWEEN 0 AND 1000);

CREATE TABLE milestones (
    id         BIGSERIAL PRIMARY KEY,
    project_id BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    title      TEXT NOT NULL,
    due_on     DATE NULL,
    state      TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open','closed')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX milestones_project ON milestones (project_id);

CREATE TABLE labels (
    id         BIGSERIAL PRIMARY KEY,
    project_id BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    color      TEXT NOT NULL
        CHECK (color IN ('ember','moss','sky','gold','rose','violet','slate','sand'))
);
CREATE UNIQUE INDEX labels_project_name ON labels (project_id, lower(name));

CREATE TABLE issues (
    id                      BIGSERIAL PRIMARY KEY,
    project_id              BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    number                  BIGINT NOT NULL,
    title                   TEXT NOT NULL,
    description             TEXT NOT NULL DEFAULT '',
    state                   TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open','closed')),
    author_id               BIGINT NOT NULL REFERENCES users(id),
    assignee_id             BIGINT NULL REFERENCES users(id) ON DELETE SET NULL,
    milestone_id            BIGINT NULL REFERENCES milestones(id) ON DELETE SET NULL,
    -- Snapshotted from the project when the quest is created (spec 6.2).
    reviewer_share_permille INT NOT NULL CHECK (reviewer_share_permille BETWEEN 0 AND 1000),
    closed_by_mr_id         BIGINT NULL REFERENCES merge_requests(id) ON DELETE SET NULL,
    closed_at               TIMESTAMPTZ NULL,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, number)
);
CREATE INDEX issues_project_state ON issues (project_id, state, number DESC);
CREATE INDEX issues_closed_by ON issues (closed_by_mr_id) WHERE closed_by_mr_id IS NOT NULL;

CREATE TABLE issue_labels (
    issue_id BIGINT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    label_id BIGINT NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
    PRIMARY KEY (issue_id, label_id)
);

CREATE TABLE issue_comments (
    id         BIGSERIAL PRIMARY KEY,
    issue_id   BIGINT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    author_id  BIGINT NOT NULL REFERENCES users(id),
    body       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    edited_at  TIMESTAMPTZ NULL,
    deleted    BOOLEAN NOT NULL DEFAULT false
);
CREATE INDEX issue_comments_issue ON issue_comments (issue_id, id);

CREATE TABLE issue_events (
    id       BIGSERIAL PRIMARY KEY,
    issue_id BIGINT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    actor_id BIGINT NULL REFERENCES users(id) ON DELETE SET NULL,
    kind     TEXT NOT NULL CHECK (kind IN ('opened','claimed','unclaimed','assigned','funded',
                 'closed','reopened','resolved','paid','reversed','refunded')),
    data     JSONB NOT NULL DEFAULT '{}',
    at       TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX issue_events_issue ON issue_events (issue_id, id);

CREATE TABLE mr_issue_links (
    mr_id    BIGINT NOT NULL REFERENCES merge_requests(id) ON DELETE CASCADE,
    issue_id BIGINT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    PRIMARY KEY (mr_id, issue_id)
);
CREATE INDEX mr_issue_links_issue ON mr_issue_links (issue_id);

ALTER TABLE ledger_txns ADD CONSTRAINT ledger_txns_issue_fk
    FOREIGN KEY (issue_id) REFERENCES issues(id) ON DELETE SET NULL;

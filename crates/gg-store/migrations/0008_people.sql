-- M6: personal namespaces, repository visibility, profiles, avatars, commit activity.

-- A project is either a team or a person's own namespace (slug = lower(username)).
ALTER TABLE projects
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'team' CHECK (kind IN ('team', 'user')),
    ADD COLUMN owner_user_id BIGINT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE projects
    ADD CONSTRAINT projects_kind_owner CHECK ((kind = 'user') = (owner_user_id IS NOT NULL));

-- Private: members only (the behaviour before M6). Public: every signed-in user may read.
ALTER TABLE repositories
    ADD COLUMN visibility TEXT NOT NULL DEFAULT 'private' CHECK (visibility IN ('private', 'public')),
    ADD COLUMN description TEXT NOT NULL DEFAULT '';

ALTER TABLE users ADD COLUMN bio TEXT NOT NULL DEFAULT '';

CREATE TABLE avatars (
    user_id      BIGINT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    content_type TEXT NOT NULL,
    bytes        BYTEA NOT NULL,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Every existing user gets a namespace; a team already holding the name pushes the
-- personal slug to <username>-<id>.
INSERT INTO projects (slug, name, description, created_by, kind, owner_user_id)
SELECT CASE WHEN EXISTS (SELECT 1 FROM projects p WHERE p.slug = lower(u.username))
            THEN lower(u.username) || '-' || u.id ELSE lower(u.username) END,
       u.display_name, '', u.id, 'user', u.id
FROM users u;
INSERT INTO project_members (project_id, user_id, role)
SELECT id, owner_user_id, 'owner' FROM projects WHERE kind = 'user';

-- Commits seen on branches, attributed by author email (user_id NULL when nobody matches).
CREATE TABLE contributions (
    repo_id      BIGINT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    oid          TEXT NOT NULL,
    user_id      BIGINT NULL REFERENCES users(id) ON DELETE SET NULL,
    author_email TEXT NOT NULL,
    day          DATE NOT NULL,
    PRIMARY KEY (repo_id, oid)
);
CREATE INDEX contributions_user_day ON contributions (user_id, day);
CREATE INDEX contributions_email ON contributions (lower(author_email));

-- Repositories whose existing history has been indexed (startup backfill).
ALTER TABLE repositories ADD COLUMN activity_indexed BOOLEAN NOT NULL DEFAULT false;

-- M6 review fixes.

-- Route words the web app uses itself (keep in sync with gg_server::slug::RESERVED).
CREATE FUNCTION gamegit_reserved(name TEXT) RETURNS BOOLEAN LANGUAGE sql IMMUTABLE AS $$
    SELECT lower(name) = ANY (ARRAY['api', 'assets', 'login', 'logout', 'admin', 'shop', 'purse',
        'tokens', 'guilds', 'teams', 'search', 'settings', 'new', 'u', 'p', 'explore', 'dashboard',
        'quests', 'help', 'favicon.ico'])
$$;

-- The namespace slug for a new user: the lowercase username, or <username>-<id> when that
-- name is reserved or already taken by a team.
CREATE FUNCTION gamegit_personal_slug(username TEXT, user_id BIGINT) RETURNS TEXT LANGUAGE sql STABLE AS $$
    SELECT CASE WHEN gamegit_reserved(username) OR EXISTS (SELECT 1 FROM projects WHERE slug = lower(username))
                THEN lower(username) || '-' || user_id ELSE lower(username) END
$$;

-- Existing namespaces that landed on a reserved word (e.g. the bootstrap user "admin").
UPDATE projects SET slug = slug || '-' || owner_user_id WHERE kind = 'user' AND gamegit_reserved(slug);

-- One person cannot approve their own merge requests: their namespace needs no approvals.
UPDATE projects SET required_approvals = 0 WHERE kind = 'user';

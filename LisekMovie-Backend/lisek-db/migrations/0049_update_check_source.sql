-- Faza 45: the update check compares commits for builds from source.
-- `update_source`: `auto` (by the type of installation), `releases` or `commits`.
-- `update_branch`: the branch to follow (NULL: the build's branch, else main).
-- `github_token_sealed`: an optional GitHub token, sealed with LISEK_SECRET_KEY
-- (private repository, higher rate limit); never sent back by the API.
ALTER TABLE server_settings
    ADD COLUMN IF NOT EXISTS update_source text NOT NULL DEFAULT 'auto',
    ADD COLUMN IF NOT EXISTS update_branch text,
    ADD COLUMN IF NOT EXISTS github_token_sealed text;

ALTER TABLE server_settings DROP CONSTRAINT IF EXISTS server_settings_update_source_check;
ALTER TABLE server_settings
    ADD CONSTRAINT server_settings_update_source_check CHECK (update_source IN ('auto', 'releases', 'commits'));
ALTER TABLE server_settings DROP CONSTRAINT IF EXISTS server_settings_update_branch_check;
ALTER TABLE server_settings
    ADD CONSTRAINT server_settings_update_branch_check CHECK (update_branch IS NULL OR length(update_branch) BETWEEN 1 AND 100);

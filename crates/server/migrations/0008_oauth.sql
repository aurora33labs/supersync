-- OAuth 2.1 for MCP clients such as the Claude apps: registered clients, short-lived codes,
-- the access a person granted, and refresh tokens. Access tokens are rows in `tokens` tied to a
-- grant; revoking the grant removes them.
CREATE TABLE oauth_clients (id TEXT PRIMARY KEY, name TEXT NOT NULL, redirect_uris TEXT NOT NULL, created_at TEXT NOT NULL);
CREATE TABLE oauth_codes (hash TEXT PRIMARY KEY, client_id TEXT NOT NULL REFERENCES oauth_clients(id) ON DELETE CASCADE, user_id TEXT NOT NULL REFERENCES users(id), redirect_uri TEXT NOT NULL, challenge TEXT NOT NULL, project_id TEXT REFERENCES projects(id) ON DELETE CASCADE, scope TEXT NOT NULL, can_share INTEGER NOT NULL, expires_at INTEGER NOT NULL);
CREATE TABLE oauth_grants (id TEXT PRIMARY KEY, client_id TEXT NOT NULL REFERENCES oauth_clients(id), user_id TEXT NOT NULL REFERENCES users(id), project_id TEXT REFERENCES projects(id), scope TEXT NOT NULL, can_share INTEGER NOT NULL, created_at TEXT NOT NULL);
CREATE INDEX oauth_grants_user ON oauth_grants(user_id);
CREATE TABLE oauth_refresh (hash TEXT PRIMARY KEY, grant_id TEXT NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE, expires_at INTEGER NOT NULL);
ALTER TABLE tokens ADD COLUMN grant_id TEXT REFERENCES oauth_grants(id) ON DELETE CASCADE;
-- Agent tokens that may create public links (granted explicitly, for publishing to other services).
ALTER TABLE tokens ADD COLUMN can_share INTEGER NOT NULL DEFAULT 0;

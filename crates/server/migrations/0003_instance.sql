-- Instance-wide settings (name, default language…) edited from the admin console.
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- Where and when each token was last used, so people can recognise and revoke sessions.
ALTER TABLE tokens ADD COLUMN last_used_at INTEGER;
ALTER TABLE tokens ADD COLUMN last_ip TEXT;
ALTER TABLE tokens ADD COLUMN user_agent TEXT;

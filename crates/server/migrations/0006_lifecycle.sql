-- Disabled accounts keep their content but can't sign in or use tokens.
ALTER TABLE users ADD COLUMN disabled INTEGER NOT NULL DEFAULT 0;
-- Which agent token acted, so activity can say "via Claude Code" and each token has a history.
-- The hash stays after the token is revoked; it is only a label then.
ALTER TABLE events ADD COLUMN via TEXT;
ALTER TABLE events ADD COLUMN token_hash TEXT;
CREATE INDEX events_token ON events(token_hash);

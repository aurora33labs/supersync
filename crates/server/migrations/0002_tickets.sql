CREATE TABLE tickets (hash TEXT PRIMARY KEY, token_hash TEXT NOT NULL REFERENCES tokens(hash) ON DELETE CASCADE, kind TEXT NOT NULL CHECK(kind IN ('upload','download')), payload TEXT NOT NULL, expires_at INTEGER NOT NULL);
CREATE INDEX tickets_token ON tickets(token_hash);

-- Full-text search over each publication's current version: title, text, tags and file names.
CREATE VIRTUAL TABLE search USING fts5(item_id UNINDEXED, project_id UNINDEXED, title, body, tags, files, tokenize = 'unicode61 remove_diacritics 2');
INSERT INTO search(item_id, project_id, title, body, tags, files)
  SELECT i.id, i.project_id, r.title, r.body, r.tags,
         COALESCE((SELECT group_concat(up.name, ' ') FROM attachments a JOIN uploads up ON up.id = a.upload_id WHERE a.item_id = i.id AND a.version = i.head), '')
  FROM items i JOIN revisions r ON r.item_id = i.id AND r.version = i.head;

-- Public read-only links to one publication (a fixed version, or always the latest).
CREATE TABLE shares (id TEXT PRIMARY KEY, hash TEXT NOT NULL UNIQUE, item_id TEXT NOT NULL REFERENCES items(id), version INTEGER, created_by TEXT NOT NULL REFERENCES users(id), created_at TEXT NOT NULL, expires_at INTEGER, password_hash TEXT, views INTEGER NOT NULL DEFAULT 0);
CREATE INDEX shares_item ON shares(item_id);
-- Short-lived keys handed out after a share's password was entered.
CREATE TABLE share_access (hash TEXT PRIMARY KEY, share_id TEXT NOT NULL REFERENCES shares(id) ON DELETE CASCADE, expires_at INTEGER NOT NULL);

CREATE TABLE comments (id TEXT PRIMARY KEY, item_id TEXT NOT NULL REFERENCES items(id), version INTEGER NOT NULL, author_id TEXT NOT NULL REFERENCES users(id), body TEXT NOT NULL, created_at TEXT NOT NULL, edited_at TEXT, via TEXT);
CREATE INDEX comments_item ON comments(item_id, created_at);

CREATE TABLE notifications (id TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id), kind TEXT NOT NULL, project_id TEXT, item_id TEXT, actor_id TEXT REFERENCES users(id), detail TEXT, created_at TEXT NOT NULL, read_at TEXT, emailed INTEGER NOT NULL DEFAULT 0);
CREATE INDEX notifications_user ON notifications(user_id, created_at);

-- Security-relevant actions for administrators (and each person's own log).
CREATE TABLE audit (seq INTEGER PRIMARY KEY AUTOINCREMENT, created_at TEXT NOT NULL, actor_id TEXT, action TEXT NOT NULL, target TEXT, ip TEXT, detail TEXT);
CREATE INDEX audit_actor ON audit(actor_id, seq);

CREATE TABLE webhooks (id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id), url TEXT NOT NULL, secret TEXT NOT NULL, events TEXT NOT NULL, created_by TEXT NOT NULL REFERENCES users(id), created_at TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1, last_seq INTEGER NOT NULL, failures INTEGER NOT NULL DEFAULT 0, next_attempt INTEGER NOT NULL DEFAULT 0, last_status INTEGER, last_error TEXT, last_delivery_at TEXT);
CREATE TABLE webhook_deliveries (id INTEGER PRIMARY KEY AUTOINCREMENT, webhook_id TEXT NOT NULL REFERENCES webhooks(id) ON DELETE CASCADE, event_seq INTEGER NOT NULL, action TEXT NOT NULL, status INTEGER, error TEXT, duration_ms INTEGER NOT NULL, created_at TEXT NOT NULL);
CREATE INDEX webhook_deliveries_hook ON webhook_deliveries(webhook_id, id);

-- Storage limit per project in bytes; NULL means only the server budget applies.
ALTER TABLE projects ADD COLUMN quota INTEGER;

-- Two-step sign-in (TOTP) and single sign-on identities.
ALTER TABLE users ADD COLUMN totp_secret TEXT;
ALTER TABLE users ADD COLUMN totp_pending TEXT;
ALTER TABLE users ADD COLUMN totp_last_step INTEGER;
CREATE TABLE recovery_codes (hash TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id));
CREATE TABLE mfa_challenges (hash TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id), expires_at INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0);
CREATE TABLE identities (id TEXT PRIMARY KEY, issuer TEXT NOT NULL, subject TEXT NOT NULL, user_id TEXT NOT NULL REFERENCES users(id), email TEXT, created_at TEXT NOT NULL, UNIQUE(issuer, subject));
CREATE TABLE oidc_states (hash TEXT PRIMARY KEY, verifier TEXT NOT NULL, nonce TEXT NOT NULL, link_user TEXT, expires_at INTEGER NOT NULL);

-- Email: a verified address for password recovery and notifications.
ALTER TABLE users ADD COLUMN email TEXT;
ALTER TABLE users ADD COLUMN email_verified INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN notify_email INTEGER NOT NULL DEFAULT 1;
CREATE TABLE email_codes (hash TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id), email TEXT NOT NULL, expires_at INTEGER NOT NULL);

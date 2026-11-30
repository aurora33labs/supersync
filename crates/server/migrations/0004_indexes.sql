-- Lookups that ran as full scans: attachments of a version (every item listing), whether an upload
-- is still attached (cleanup, snapshots), blob sharing by hash, and per-user tokens and projects.
CREATE INDEX attachments_version ON attachments(item_id,version);
CREATE INDEX attachments_upload ON attachments(upload_id);
CREATE INDEX uploads_hash ON uploads(project_id,sha256);
CREATE INDEX tokens_user ON tokens(user_id);
CREATE INDEX members_user ON members(user_id);

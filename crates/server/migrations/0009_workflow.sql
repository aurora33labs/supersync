-- Each project may define a workflow: an ordered list of statuses, each in one of four fixed
-- categories, so filters and agents can ask "what is still pending" whatever the names are.
CREATE TABLE statuses (id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE, name TEXT NOT NULL, color TEXT NOT NULL, category TEXT NOT NULL CHECK(category IN ('todo','active','done','closed')), position INTEGER NOT NULL);
CREATE INDEX statuses_project ON statuses(project_id, position);
-- The status belongs to the publication, not to a version: changing it never creates one.
ALTER TABLE items ADD COLUMN status_id TEXT REFERENCES statuses(id);
ALTER TABLE items ADD COLUMN status_at TEXT;
ALTER TABLE items ADD COLUMN status_by TEXT;
CREATE INDEX items_status ON items(project_id, status_id);
-- What changed, for events that need more than the action (a status change: from and to).
ALTER TABLE events ADD COLUMN detail TEXT;

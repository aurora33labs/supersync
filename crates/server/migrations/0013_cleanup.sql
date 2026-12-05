-- Cleanup suggestions: when each publication went to the trash, suggestions people dismissed,
-- and when each project's owner was last told about pending suggestions.
ALTER TABLE items ADD COLUMN trashed_at INTEGER;
UPDATE items SET trashed_at=coalesce(
    (SELECT max(CAST(strftime('%s', e.created_at) AS INTEGER)) FROM events e WHERE e.item_id=items.id AND e.action='trashed'),
    CAST(strftime('%s','now') AS INTEGER))
WHERE trashed=1;
CREATE TABLE cleanup_dismissed (item_id TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('trash','purge')), until INTEGER NOT NULL, PRIMARY KEY(item_id, kind));
ALTER TABLE projects ADD COLUMN cleanup_notified_at INTEGER;

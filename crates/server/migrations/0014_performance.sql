-- Search rows keyed by the publication's rowid (items.seq, never reused), so refreshing or
-- removing one is a rowid lookup instead of a scan of the whole full-text table.
DELETE FROM search;
INSERT INTO search(rowid, item_id, project_id, title, body, tags, files)
  SELECT i.seq, i.id, i.project_id, r.title, r.body, r.tags,
         COALESCE((SELECT group_concat(up.name, ' ') FROM attachments a JOIN uploads up ON up.id = a.upload_id WHERE a.item_id = i.id AND a.version = i.head), '')
  FROM items i JOIN revisions r ON r.item_id = i.id AND r.version = i.head;

-- Unfinished uploads (each person's pending bytes, the pending count) without scanning them all.
CREATE INDEX uploads_pending ON uploads(user_id, size) WHERE complete = 0;

-- Bytes reserved by every upload, kept by triggers so the storage budget check, health and
-- metrics read one row instead of summing the whole table.
CREATE TABLE storage_used (id INTEGER PRIMARY KEY CHECK (id = 1), bytes INTEGER NOT NULL);
INSERT INTO storage_used(id, bytes) SELECT 1, COALESCE(sum(size), 0) FROM uploads;
CREATE TRIGGER uploads_used_insert AFTER INSERT ON uploads BEGIN
  UPDATE storage_used SET bytes = bytes + NEW.size WHERE id = 1;
END;
CREATE TRIGGER uploads_used_delete AFTER DELETE ON uploads BEGIN
  UPDATE storage_used SET bytes = bytes - OLD.size WHERE id = 1;
END;
CREATE TRIGGER uploads_used_size AFTER UPDATE OF size ON uploads BEGIN
  UPDATE storage_used SET bytes = bytes - OLD.size + NEW.size WHERE id = 1;
END;

-- Search rows keyed by the publication's rowid (items.seq, never reused), so refreshing or
-- removing one is a rowid lookup instead of a scan of the whole full-text table.
DELETE FROM search;
INSERT INTO search(rowid, item_id, project_id, title, body, tags, files)
  SELECT i.seq, i.id, i.project_id, r.title, r.body, r.tags,
         COALESCE((SELECT group_concat(up.name, ' ') FROM attachments a JOIN uploads up ON up.id = a.upload_id WHERE a.item_id = i.id AND a.version = i.head), '')
  FROM items i JOIN revisions r ON r.item_id = i.id AND r.version = i.head;

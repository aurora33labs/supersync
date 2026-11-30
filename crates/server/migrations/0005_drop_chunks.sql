-- Agent uploads can arrive in blocks: the ticket stays valid until the last block and remembers
-- the upload it is filling.
ALTER TABLE tickets ADD COLUMN upload_id TEXT;

-- How a project looks in lists: a colour, one of the built-in icons and an optional cover image
-- (stored as covers/<project>.webp; the number is its version, 0 when there is none).
ALTER TABLE projects ADD COLUMN color TEXT;
ALTER TABLE projects ADD COLUMN icon TEXT;
ALTER TABLE projects ADD COLUMN cover INTEGER NOT NULL DEFAULT 0;

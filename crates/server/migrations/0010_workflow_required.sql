-- Every project has a workflow; projects that got the default one automatically are marked so
-- their owner is asked to review it.
ALTER TABLE projects ADD COLUMN workflow_auto INTEGER NOT NULL DEFAULT 0;

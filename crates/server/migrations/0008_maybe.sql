-- Who is going lives in the brief (jsonb); nothing to change for it.

-- Maybe (milestone 7 additions): liked, kept for later, not a decision.
ALTER TABLE ideas DROP CONSTRAINT ideas_status_check;
ALTER TABLE ideas ADD CONSTRAINT ideas_status_check
    CHECK (status IN ('new', 'kept', 'maybe', 'placed', 'dismissed'));
-- A short label the agent gives similar ideas ("Hikes near Banff").
ALTER TABLE ideas ADD COLUMN group_name text NOT NULL DEFAULT '';

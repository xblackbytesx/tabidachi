-- Stuck asks (2026-12-15): the Hermes run behind an ask, so Tabidachi can
-- stop it after any early end (a restart included), follow it again after
-- a restart, and say what Hermes last said about it.
ALTER TABLE agent_runs
    ADD COLUMN remote_run text,
    -- Hermes's word for the run when last heard: queued, running,
    -- waiting_for_approval, stopping, completed, failed, cancelled,
    -- interrupted, or gone (Hermes no longer knows it). Empty: not asked.
    ADD COLUMN remote_status text NOT NULL DEFAULT '';

CREATE INDEX agent_runs_remote_open ON agent_runs (user_id, agent)
    WHERE remote_run IS NOT NULL AND remote_status NOT IN ('completed', 'failed', 'cancelled', 'interrupted', 'gone');

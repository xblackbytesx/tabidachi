-- Planning from nothing (milestone 5): the trip brief and home places.

-- The rough idea a trip starts from (core `brief::Brief`), written through
-- `SetTrip` so it is journaled.
ALTER TABLE trips ADD COLUMN brief jsonb NOT NULL DEFAULT '{}';
-- Where the route starts and ends.
ALTER TABLE trips ADD COLUMN home uuid REFERENCES places (id) ON DELETE SET NULL;
-- A person's default home, filled into new trips.
ALTER TABLE users ADD COLUMN home uuid REFERENCES places (id) ON DELETE SET NULL;

-- Asks from the Route view.
ALTER TABLE agent_runs DROP CONSTRAINT agent_runs_focus_kind_check;
ALTER TABLE agent_runs ADD CONSTRAINT agent_runs_focus_kind_check
    CHECK (focus_kind IN ('trip', 'route', 'stop', 'day', 'item'));

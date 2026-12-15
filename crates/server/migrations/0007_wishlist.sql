-- Bounds, wishlist, draft (milestone 7). The start is the trip's home
-- (milestone 5); the end, when it differs, is its own place. Fixed days
-- live in the brief (jsonb), so they are journaled through `SetTrip`.
ALTER TABLE trips ADD COLUMN end_place uuid REFERENCES places (id) ON DELETE SET NULL;

-- Ideas for the whole trip, before there are stops: no stop.
ALTER TABLE ideas ALTER COLUMN stop DROP NOT NULL;
-- The official page, as the agent gave it (https only; never fetched).
ALTER TABLE ideas ADD COLUMN url text NOT NULL DEFAULT '';
-- Tickets or a reservation: needed, advised, not needed, or not known.
ALTER TABLE ideas ADD COLUMN tickets text NOT NULL DEFAULT 'unknown'
    CHECK (tickets IN ('required', 'advised', 'no', 'unknown'));
ALTER TABLE ideas ADD COLUMN tickets_note text NOT NULL DEFAULT '';

-- Asks from the Wishlist view, and drafts.
ALTER TABLE agent_runs DROP CONSTRAINT agent_runs_focus_kind_check;
ALTER TABLE agent_runs ADD CONSTRAINT agent_runs_focus_kind_check
    CHECK (focus_kind IN ('trip', 'route', 'wishlist', 'draft', 'stop', 'day', 'item'));

-- What a draft left out of the wanted ideas, and why: [[title, reason]].
ALTER TABLE proposals ADD COLUMN left_out jsonb NOT NULL DEFAULT '[]';

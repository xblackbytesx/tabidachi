-- Photos on plans, and better sources (AGENTS.md, "Photos plan").

-- A plan's photo, like a stop's cover: presentation, set outside the
-- operations.
ALTER TABLE items ADD COLUMN image uuid REFERENCES images (id) ON DELETE SET NULL;
CREATE INDEX items_image ON items (image) WHERE image IS NOT NULL;

-- The place's OpenStreetMap `wikidata` tag ('Q12345'), the surest way to
-- its own photo.
ALTER TABLE places ADD COLUMN wikidata text NOT NULL DEFAULT '';

-- A photo an agent found for a stop or plan that already has one: it waits
-- for the traveler (use it, or keep theirs).
CREATE TABLE photo_picks (
    id         uuid PRIMARY KEY,
    trip       uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    run        uuid REFERENCES agent_runs (id) ON DELETE SET NULL,
    stop       uuid REFERENCES stops (id) ON DELETE CASCADE,
    item       uuid REFERENCES items (id) ON DELETE CASCADE,
    image      uuid NOT NULL REFERENCES images (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((stop IS NULL) <> (item IS NULL))
);
CREATE INDEX photo_picks_trip ON photo_picks (trip, created_at);
CREATE INDEX photo_picks_image ON photo_picks (image);

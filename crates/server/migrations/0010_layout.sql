-- Trip layout (2026-12-16): the agent column open or folded to a rail,
-- and the itinerary centered (days one under another) or full width.
ALTER TABLE users
    ADD COLUMN desk_open boolean NOT NULL DEFAULT true,
    ADD COLUMN trip_width text NOT NULL DEFAULT 'centered' CHECK (trip_width IN ('centered', 'full'));

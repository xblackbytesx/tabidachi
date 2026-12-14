-- Before the first release (2.0.0): indexes for the foreign keys that
-- deletes cascade through or set to NULL, so purging a removed stop or plan
-- and deleting a trip read by index instead of scanning.

CREATE INDEX days_stop ON days (stop);
CREATE INDEX items_day ON items (day);
CREATE INDEX bookings_trip ON bookings (trip);
CREATE INDEX imports_trip ON imports (trip);
CREATE INDEX ideas_item ON ideas (item) WHERE item IS NOT NULL;
CREATE INDEX proposals_run ON proposals (run);

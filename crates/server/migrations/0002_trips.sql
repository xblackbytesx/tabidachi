-- Trips entered by hand (milestone 2). The shape is tabidachi-core's
-- `trip::Trip`; every write goes through `ops` and `trips::change`, under
-- one advisory lock per trip. Rows carry `version` so a form left open in
-- another tab is refused instead of overwriting newer edits.

-- Pictures for trip and stop covers: uploads and library photos, stored
-- re-encoded under TABIDACHI_DATA_DIR/images/<id>-<width>.jpg.
CREATE TABLE images (
    id         uuid PRIMARY KEY,
    owner      uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    source     text NOT NULL CHECK (source IN ('upload', 'wikimedia', 'pexels', 'unsplash')),
    -- The page that credits it (not the file), its author and license.
    source_url text NOT NULL DEFAULT '',
    author     text NOT NULL DEFAULT '',
    license    text NOT NULL DEFAULT '',
    width      integer NOT NULL,
    height     integer NOT NULL,
    -- The accent taken from it, '#rrggbb'.
    accent     text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX images_owner ON images (owner);

-- Real places, from a search. Shared by a person's trips.
CREATE TABLE places (
    id         uuid PRIMARY KEY,
    owner      uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       text NOT NULL,
    -- The neighborhood or town and the country, for telling places apart.
    area       text NOT NULL DEFAULT '',
    country    text NOT NULL DEFAULT '',
    lat        double precision NOT NULL,
    lon        double precision NOT NULL,
    osm_type   text NOT NULL DEFAULT '',
    osm_id     bigint NOT NULL DEFAULT 0,
    -- What the zone table suggests for these coordinates.
    tz         text,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX places_osm ON places (owner, osm_type, osm_id) WHERE osm_id <> 0;

CREATE TABLE trips (
    id         uuid PRIMARY KEY,
    owner      uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    title      text NOT NULL,
    -- NULL while the dates are open ("10 days, maybe April").
    start_date date,
    version    bigint NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX trips_owner ON trips (owner);

-- Where you sleep, in route order. Removed stops keep their row (and their
-- days and plans) for a day, for Undo.
CREATE TABLE stops (
    id         uuid PRIMARY KEY,
    trip       uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    sort       bigint NOT NULL,
    name       text NOT NULL,
    place      uuid REFERENCES places (id) ON DELETE SET NULL,
    nights     smallint NOT NULL CHECK (nights BETWEEN 0 AND 365),
    tz         text,
    -- Set outside the operations (covers.rs): presentation, fetched by the
    -- server. The trip's own cover is its first stop's.
    cover      uuid REFERENCES images (id) ON DELETE SET NULL,
    version    bigint NOT NULL DEFAULT 1,
    deleted_at timestamptz
);
CREATE INDEX stops_trip ON stops (trip);

-- A day belongs to the stop where you sleep that night; NULL is the way home.
CREATE TABLE days (
    id      uuid PRIMARY KEY,
    trip    uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    stop    uuid REFERENCES stops (id) ON DELETE CASCADE,
    idx     smallint NOT NULL,
    label   text NOT NULL DEFAULT '',
    notes   text NOT NULL DEFAULT '',
    version bigint NOT NULL DEFAULT 1
);
CREATE INDEX days_trip ON days (trip);

CREATE TABLE items (
    id           uuid PRIMARY KEY,
    trip         uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    day          uuid NOT NULL REFERENCES days (id) ON DELETE CASCADE,
    kind         text NOT NULL CHECK (kind IN ('activity', 'meal', 'transit', 'note')),
    title        text NOT NULL,
    -- Civil times in the stop's zone; transit legs carry their own.
    start_time   time,
    end_time     time,
    duration_min integer,
    place        uuid REFERENCES places (id) ON DELETE SET NULL,
    notes        text NOT NULL DEFAULT '',
    url          text NOT NULL DEFAULT '',
    optional     boolean NOT NULL DEFAULT false,
    sort         bigint NOT NULL,
    version      bigint NOT NULL DEFAULT 1,
    deleted_at   timestamptz
);
CREATE INDEX items_trip ON items (trip);

CREATE TABLE transit_legs (
    item        uuid NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    seq         smallint NOT NULL,
    mode        text NOT NULL CHECK (mode IN ('flight', 'train', 'bus', 'ferry', 'car', 'walk', 'other')),
    carrier     text NOT NULL DEFAULT '',
    from_name   text NOT NULL DEFAULT '',
    from_code   text NOT NULL DEFAULT '',
    from_place  uuid REFERENCES places (id) ON DELETE SET NULL,
    from_time   time,
    from_offset smallint NOT NULL DEFAULT 0,
    from_tz     text,
    to_name     text NOT NULL DEFAULT '',
    to_code     text NOT NULL DEFAULT '',
    to_place    uuid REFERENCES places (id) ON DELETE SET NULL,
    to_time     time,
    to_offset   smallint NOT NULL DEFAULT 0,
    to_tz       text,
    PRIMARY KEY (item, seq)
);

-- A reservation: a stop's stay, or one plan's booking.
CREATE TABLE bookings (
    id        uuid PRIMARY KEY,
    trip      uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    stop      uuid UNIQUE REFERENCES stops (id) ON DELETE CASCADE,
    item      uuid UNIQUE REFERENCES items (id) ON DELETE CASCADE,
    status    text NOT NULL CHECK (status IN ('idea', 'held', 'booked', 'cancelled')),
    provider  text NOT NULL DEFAULT '',
    -- For a stay: where you sleep.
    name      text NOT NULL DEFAULT '',
    place     uuid REFERENCES places (id) ON DELETE SET NULL,
    check_in  time,
    check_out time,
    CHECK ((stop IS NULL) <> (item IS NULL))
);

-- The only place sensitive values live (AGENTS.md, "Privacy"). Sealed with
-- XChaCha20-Poly1305; the associated data is the row id and class, so a
-- value copied onto another row or class does not open.
CREATE TABLE private_values (
    id         uuid PRIMARY KEY,
    trip       uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    owner_kind text NOT NULL CHECK (owner_kind IN ('trip', 'stop', 'item')),
    owner_id   uuid NOT NULL,
    class      text NOT NULL CHECK (class IN ('booking_refs', 'flight_numbers', 'travelers', 'stay_addresses',
                                              'contacts', 'money', 'private_notes')),
    label      text NOT NULL,
    sealed     bytea NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX private_values_owner ON private_values (trip, owner_id);

-- Every applied change: who, the operations (never a private value), when.
-- Provenance for agent edits from milestone 4; nothing rebuilds from it.
CREATE TABLE trip_changes (
    id      bigserial PRIMARY KEY,
    trip    uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    user_id uuid REFERENCES users (id) ON DELETE SET NULL,
    actor   text NOT NULL,
    ops     jsonb NOT NULL,
    at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX trip_changes_trip ON trip_changes (trip, id);

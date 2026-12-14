-- Trips in and out (milestone 3): imports, share links, API tokens,
-- read-only extras (phrasebooks).

-- A street address, kept with places that came from an import.
ALTER TABLE places ADD COLUMN address text NOT NULL DEFAULT '';

-- An imported file, sealed (AAD: id + "/import"). Pending for a day while
-- the preview is open; once imported it stays until its trip is deleted,
-- so a report can be read again and milestone 4 can revisit v1's options.
CREATE TABLE imports (
    id         uuid PRIMARY KEY,
    owner      uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind       text NOT NULL CHECK (kind IN ('v1', 'v2')),
    status     text NOT NULL CHECK (status IN ('pending', 'done')),
    sealed     bytea NOT NULL,
    -- The report (core `build::Report`): structure and messages, and the
    -- suggested private values only while pending.
    report     jsonb NOT NULL DEFAULT '{}',
    trip       uuid REFERENCES trips (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz,
    CHECK ((status = 'pending') = (expires_at IS NOT NULL)),
    CHECK (status = 'pending' OR trip IS NOT NULL)
);
CREATE INDEX imports_owner ON imports (owner);

-- Read-only links to one trip, for people without an account.
CREATE TABLE trip_shares (
    id         uuid PRIMARY KEY,
    trip       uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    name       text NOT NULL,
    -- SHA-256 of the token; the token itself is shown once.
    token_hash bytea NOT NULL UNIQUE,
    -- Private classes the link shows (none by default).
    classes    text[] NOT NULL DEFAULT '{}',
    expires_at timestamptz,
    last_used  timestamptz,
    revoked_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX trip_shares_trip ON trip_shares (trip);

-- Bearer tokens for the read-only API.
CREATE TABLE api_tokens (
    id         uuid PRIMARY KEY,
    owner      uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       text NOT NULL,
    token_hash bytea NOT NULL UNIQUE,
    classes    text[] NOT NULL DEFAULT '{}',
    last_used  timestamptz,
    revoked_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX api_tokens_owner ON api_tokens (owner);

-- Trip extras, read-only until a later milestone edits them. The body is
-- validated by core (`extras::Phrasebook` for kind 'phrasebook').
CREATE TABLE extras (
    id   uuid PRIMARY KEY,
    trip uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    kind text NOT NULL CHECK (kind IN ('phrasebook')),
    sort integer NOT NULL,
    body jsonb NOT NULL
);
CREATE INDEX extras_trip ON extras (trip, sort);

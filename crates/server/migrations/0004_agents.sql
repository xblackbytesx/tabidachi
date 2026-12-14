-- The agent desk (milestone 4): agents, the traveler profile, runs, ideas
-- and change proposals.

-- An agent a person brought: a model endpoint (Tabidachi runs the loop) or
-- a Hermes agent (it runs its own). The facts are declared by the person,
-- never inferred from the URL.
CREATE TABLE agents (
    id         uuid PRIMARY KEY,
    owner      uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       text NOT NULL,
    kind       text NOT NULL CHECK (kind IN ('openai', 'hermes')),
    base_url   text NOT NULL,
    model      text NOT NULL DEFAULT '',
    -- The API key, sealed (AAD: id + "/agent-key"); NULL for none.
    key_sealed bytea,
    location   text NOT NULL CHECK (location IN ('local', 'cloud')),
    web        boolean NOT NULL,
    -- Private classes it may see.
    classes    text[] NOT NULL DEFAULT '{}',
    is_default boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX agents_owner ON agents (owner);
CREATE UNIQUE INDEX agents_one_default ON agents (owner) WHERE is_default;

-- What a travel agent learns about you (core `traveler::Traveler`).
CREATE TABLE traveler_profiles (
    user_id    uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    body       jsonb NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- One ask of an agent. The transcript (what it was sent and what it
-- answered, tool calls included) is sealed (AAD: id + "/run").
CREATE TABLE agent_runs (
    id          uuid PRIMARY KEY,
    trip        uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    agent       uuid REFERENCES agents (id) ON DELETE SET NULL,
    -- Kept when the agent is removed.
    agent_name  text NOT NULL,
    focus_kind  text NOT NULL CHECK (focus_kind IN ('trip', 'stop', 'day', 'item')),
    focus_id    uuid,
    ask         text NOT NULL,
    status      text NOT NULL CHECK (status IN ('running', 'asking', 'done', 'failed', 'stopped')),
    -- A sentence for the panel when it failed.
    error       text,
    -- The agent's short note to the traveler.
    note        text NOT NULL DEFAULT '',
    -- The question it asked, when it asked one: {question, answers, chosen}.
    question    jsonb,
    transcript  bytea,
    tokens_in   integer,
    tokens_out  integer,
    started_at  timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz
);
CREATE INDEX agent_runs_trip ON agent_runs (trip, started_at DESC);
-- One run per trip at a time.
CREATE UNIQUE INDEX agent_runs_one_running ON agent_runs (trip) WHERE status = 'running';

-- Idea cards on a stop's board.
CREATE TABLE ideas (
    id         uuid PRIMARY KEY,
    trip       uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    stop       uuid NOT NULL REFERENCES stops (id) ON DELETE CASCADE,
    -- NULL for ideas that came from a v1 file's day options.
    run        uuid REFERENCES agent_runs (id) ON DELETE SET NULL,
    source     text NOT NULL DEFAULT '',
    title      text NOT NULL,
    kind       text NOT NULL CHECK (kind IN ('sight', 'activity', 'food', 'day_trip', 'shop', 'other')),
    why        text NOT NULL DEFAULT '',
    minutes    smallint,
    notes      text NOT NULL DEFAULT '',
    place      uuid REFERENCES places (id) ON DELETE SET NULL,
    image      uuid REFERENCES images (id) ON DELETE SET NULL,
    status     text NOT NULL CHECK (status IN ('new', 'kept', 'placed', 'dismissed')),
    -- The plan it became.
    item       uuid REFERENCES items (id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    decided_at timestamptz
);
CREATE INDEX ideas_stop ON ideas (stop, created_at);
CREATE INDEX ideas_trip ON ideas (trip);

-- A batch of changes in ids (core `agent::proposal::Planned`), shown as
-- ghost items until the traveler decides.
CREATE TABLE proposals (
    id         uuid PRIMARY KEY,
    trip       uuid NOT NULL REFERENCES trips (id) ON DELETE CASCADE,
    run        uuid NOT NULL REFERENCES agent_runs (id) ON DELETE CASCADE,
    summary    text NOT NULL DEFAULT '',
    changes    jsonb NOT NULL,
    -- What was refused when it was made: [[position, reason], ...].
    refused    jsonb NOT NULL DEFAULT '[]',
    status     text NOT NULL CHECK (status IN ('pending', 'accepted', 'partly', 'dismissed')),
    -- Positions of the accepted changes.
    accepted   integer[] NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now(),
    decided_at timestamptz
);
CREATE INDEX proposals_trip ON proposals (trip, created_at);

-- "Turn v1 options into ideas" is offered once per imported v1 file.
ALTER TABLE imports ADD COLUMN options_done boolean NOT NULL DEFAULT false;

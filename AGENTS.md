# Tabidachi: agent guide and decision register

Tabidachi is a self-hosted trip planner that ends in a beautiful, easy to
follow itinerary. You can type in a trip you already booked, or start with
nothing and plan it together with an AI agent you bring yourself. Either
way you stay in charge: the agent suggests, you decide.

This is the second Tabidachi, a rewrite of the first one (Go, 1.x).
Everything is named `tabidachi`; versions tell them apart. It also takes
the lessons of tripsmith, an agent harness for trips that worked as
engineering but put the agent in charge.

This file is the contract. Record decisions here when they are made, with
the date and the reason, and keep it true to the code: mark what is planned
as planned. Never use em dashes.

**Status: contract approved 2026-12-14 (every choice as recommended, see
"Settled answers"). Milestone 1 (skeleton) built 2026-12-14. Milestone 2
(the itinerary by hand) built 2026-12-14, see "Milestone 2 (built)" for
what differs from its plan. Milestone 3 (bring trips in, take them out)
built 2026-12-14, see "Milestone 3 (built)"; its exit criteria (the
owner's real v1 exports, a fresh instance, a phone, `curl`) are the
owner's to run. Milestone 4 (the agent desk, with a Hermes agent kind
added on approval) built 2026-12-14, see "Milestone 4 (built)"; its exit
criteria (the owner's llama-swap and a cloud agent on a real trip) are
the owner's to run. Release 2.0.0 prepared 2026-12-14 (see "Release
2.0.0 prep"); the tag is the owner's. Milestone 5 (planning from
nothing) built 2026-12-14, see "Milestone 5 (built)"; its exit criteria
(the owner's local and cloud agents on a blank trip) are the owner's to
run. 2026-12-14: the owner chose a polish pass on what exists before new
features; confirmations and MCP moved to milestone 7, their plan kept
unanswered. Milestone 6 (polish) built 2026-12-14, see "Milestone 6
(built)"; the owner's own use on a phone and a computer is its exit.
2026-12-15: milestone 7 (bounds, wishlist, draft) approved, every
choice as recommended, and built the same day, see "Milestone 7
(built)"; workspace `2.2.0-dev`; its exit (the BC trip in "Done when"
with the owner's own agents) is the owner's. Confirmations and MCP are
milestone 8. Milestone 7 additions (who is going, Maybe) approved and
built the same day, see "Milestone 7 additions (built)".
Stuck asks (see and stop them, ask again) approved 2026-12-15, every
choice as recommended, and built 2026-12-16, see "Stuck asks (built)".
Trip layout (the agent column, centered or full, Preview) approved
2026-12-16, every choice as recommended, and built the same day, see
"Trip layout (built)". Calm trip view (suggestions in the agent column,
decisions that swap one card, More as a popover) approved 2026-12-16,
every choice as recommended, and built the same day, see "Calm trip view
(built)". Release 0.1.0 (the first public release) prepared 2026-12-16,
see "Release 0.1.0 prep"; the tag is the owner's. "Photos plan"
drafted 2026-12-16, approved 2026-12-17 with every choice as
recommended, and built the same day as release 0.2.0, see "Photos
(built)"; its exit criteria (a real 1.x import, a Hermes agent, the
owner's server) are the owner's to run, and the tag is the owner's.**

## Why a second version

What the owner said about the two earlier projects (2026-12-14):

- **Tabidachi v1**: the visual result was good (cover images, leg banners,
  day timeline) and hand entry was the right idea, but the editor was bad.
  It had a separate edit page, nested forms per leg, day and event, and a
  dialog for every change. Its AI support was prompt text to paste into
  ChatGPT by hand.
- **tripsmith**: too dependent on a fully agentic workflow, and the fixed
  interview questions did not work well. It got overwhelming fast. Its
  engineering lessons are good and carry over (see "Lessons kept").
- **The goal**: going to a travel agency. They learn what you like, suggest
  things to do and see near where you will be, and you choose. The result
  is always a visual itinerary.

## The product idea: the agent proposes, you place

Approaches compared (2026-12-14):

| Approach | Who drives | Verdict |
|---|---|---|
| A. Chat first (tripsmith) | the agent; the itinerary is a side effect of the conversation | Rejected: the owner's main complaint. Long chat, the plan changes under you |
| B. Editor first with a prompt export (v1) | you, alone | Rejected: no help |
| C. Inline copilot: ghost items appear inside days, accept with one click | mixed, per item | Good for filling gaps, but noisy when it fires on its own; it becomes the overwhelming page again |
| **D. The travel agency desk** (recommended) | you; the agent answers when asked, and only through proposals | **Recommended**, with C's ghost items as its way to show a proposal |

**D in practice.** The itinerary is the one main surface. The agent can
never write to it directly. Everything it produces is a **proposal**:

- **Ideas** are loose suggestion cards (a place, an activity, a restaurant,
  a day trip) with a photo, why it fits you, how far it is from where you
  stay, typical time needed and opening notes. They collect on the
  **Ideas board** of a stop (a stop is a place where you stay). You drag
  an idea onto a day, keep it on the board for later, or dismiss it.
- **Changes** are a small batch of edits (for example "fill Thursday
  afternoon", or "here is a rough route for 14 days"). They show in place
  as ghost items, like a diff in a code editor, and you accept all, some
  or none.

This is how a coding harness works: the itinerary is the repo, a proposal
is a diff, you review it. The coding harness rule that matters most:
**you always ask with a context.** The agent panel opens from the thing
you are looking at ("this afternoon", "near my hotel", "a rainy day plan
for Kyoto", "this whole stop"), and it knows that context without you
typing it. The free conversation is still there, but you rarely need it.

**No interview.** Instead of fixed questions there are two things you fill
in when you want to:

- a **traveler profile** per person, kept across trips: interests as
  chips (food markets, architecture, hiking, no museums), pace, budget
  feel, mobility, dietary needs;
- a **trip brief**: who is going, rough dates or "10 days, maybe April",
  must-sees, things to avoid.

The agent may ask **one** question, and only when the answer changes what
it proposes. It shows the question as choice buttons on its proposal
("Day trips out of Kyoto? Yes / No"), never as a form to fill in first.

**The phases of a trip are views, not steps.** Sketch (where and how long),
Shape (stops and nights), Fill (days), Book (mark items booked, add
references), Travel (today, offline friendly). You can enter at any phase:
a trip you already booked starts at Book, a blank trip at Sketch. Nothing
pushes you to the next phase.

## Entering a trip you already planned

This must be fast, because it is the most common case.

1. **Quick add**: every day has one input line. Type
   `10:00 Fushimi Inari` or `KL861 AMS 11:55 KIX 08:35+1`. The server
   parses times, flight-like codes and a place, looks the place up
   (with a dropdown to choose the right one), and creates the item. No dialog.
2. **Paste a confirmation**: paste the text of a booking email (or drop a
   PDF) on the trip. An agent extracts the flights, stays and tickets into
   a proposal you review. Confirmations hold the most private data, so this
   uses the agent marked for it (default: a local one), and the extraction
   is refused for an agent whose profile does not allow booking details.
3. **Import a v1 export**: Tabidachi v1 JSON (`schemaVersion: "1.0"`) is
   converted into v2's own model (see "Data model" and "v1 import"), so
   existing trips move over.

Editing is in place. The trip page is both the itinerary and the editor;
there is no separate edit page. Clicking an item opens a side sheet with
only the fields for its kind. You can drag items between days and stops, with
a keyboard "Move to..." menu as the fallback.

## Data model (settled in principle, tables drawn in milestone 2)

**Settled 2026-12-14 (owner): v2 has its own data model.** Old trips
come in through a conversion, never by adopting v1's schema to stay
compatible. v1's shape is an input format, nothing more.

v1 kept the whole trip in one JSONB document: strings for dates, times
and coordinates, booking fields scattered over events, and arrays
addressed by position. v2 uses tables with real types. The split between
the plan and the reservations follows schema.org (`Trip`, `Reservation`,
`FlightReservation`, `LodgingReservation`), where a booking is separate
from the things it covers.

| Entity | What it is | Notes |
|---|---|---|
| `trip` | title, brief, nullable dates, home place, cover | "10 days, maybe April" is valid |
| `traveler` | a person on the trip | names are in the `travelers` class |
| `stop` | a place you stay for one or more nights, in order | own time zone, cover and accent; v1 "leg" |
| `day` | a date, or a day number while the dates are open | belongs to a stop; a travel day can sit between two stops |
| `item` | one thing in a day: `activity`, `meal`, `transit`, `stay`, `note` | optional start, end or duration; `optional`; position in the day by a sort key, not an array index |
| `transit_leg` | from, to, departure and arrival with their own time zones, mode, carrier | one item can hold several legs (a connection) |
| `place` | a real place: name, coordinates, area, OSM id, address | shared by items and ideas; the exact address of a stay is in `stay_addresses` |
| `booking` | a reservation: kind, provider, status (idea, held, booked, cancelled), dates | linked to one or more items: a return flight, a five-night hotel, a rail pass |
| `private_value` | one sensitive value: its class, its label, the value sealed at rest | belongs to a booking, item, traveler or trip; the only place sensitive data lives, which makes disclosure profiles and the tripwire possible |
| `idea` | a proposal card on a stop's Ideas board | can be placed on a day, which turns it into an item |
| `extra` | trip sections such as a phrasebook or packing list | typed per kind; v1's phrasebooks land here |

## v1 import (planned, milestone 3)

A pure mapping in `tabidachi-core` (`import::v1`): v1 JSON in, a v2 trip
plus an **import report** out. Nothing is written until you confirm the
preview.

- leg -> `stop` (destination, region, dates, cover); leg accommodation ->
  a `stay` item per night range plus a `booking`, with
  `bookingReference` -> `private_value` (`booking_refs`) and the address
  -> `stay_addresses`;
- day -> `day` (v1 `type` arrival/departure/travel/rest/flexible becomes
  a label; travel days sit between stops);
- event `activity` -> `item` `activity` with a `place` built from
  location, address and the coordinates (parsed from strings);
- event `transit` -> `item` `transit` with one `transit_leg`;
  `flightNumber` -> `private_value` (`flight_numbers`), `bookingReference`
  -> `booking_refs`;
- event `accommodation` with check-in or check-out -> folded into the
  stop's stay, not duplicated;
- day `options` -> `idea` cards on the stop's board (the selected option's
  events become items), a natural fit for the new Ideas board;
- phrasebooks -> an `extra` of kind phrasebook; cover and event images
  are downloaded again into v2's store.

**Partial, never silent.** Whatever does not parse (a date like "late
March", a coordinate that is not a number, an unknown event type) is kept
as text in the item's notes and listed in the report, never dropped and
never failing the whole import. Unmarked notes go through the private
pattern scan, which offers to move likely codes into private fields.
Tests use the real v1 sample trips as fixtures. Export is v2's own
versioned JSON; there is no v1 export.

## Bring your own agent (BYOA)

Two ways to bring an agent, both on the same privacy rules:

1. **A model endpoint** (OpenAI compatible: llama-swap, Converge,
   OpenRouter, Ollama, OpenAI, and Gemini's compatible endpoint).
   Tabidachi runs the agent loop and offers it Tabidachi's own tools
   (below). It is the default and the most controlled option.
2. **An external agent over MCP** (for example a local Hermes agent,
   opencode or Claude Code). Tabidachi is an MCP server: an agent token
   gives the agent a trip's context and the propose tools, never a direct
   write. The agent uses its own tools, including its own web search,
   which Tabidachi cannot see.

Each agent has **declared** facts set by its owner, never inferred from a
URL (as in tripsmith and Converge): where it runs (`local` or `cloud`),
whether it can reach the web, and its disclosure profile.

### Tools Tabidachi offers its agents

Deliberately few, chosen to ground "what is near where I stay":

- `places_near(stop or item, kind, radius)`: OpenStreetMap (Nominatim and
  Overpass, configurable URLs);
- `guide(destination)`: the Wikivoyage "See", "Do" and "Eat" sections;
- `search(query)`: SearXNG when configured;
- `read_page(url)`: an SSRF guarded fetch with a size limit;
- `propose_ideas`, `propose_changes`, `ask_choice`: the only ways to
  produce output.

## Privacy: disclosure profiles

The owner's requirement: per agent, the person decides how much private
detail the agent sees. Local models are encouraged and get broad access by
default. Leaks are always possible.

**Sensitive data is a type, not a guess.** Every sensitive value lives in
a field with a sensitivity class, not mixed into free text:

| Class | Examples |
|---|---|
| `booking_refs` | booking references, confirmation codes, ticket numbers, PNRs |
| `flight_numbers` | flight and train numbers, seats |
| `travelers` | names, ages, passport and loyalty numbers |
| `stay_addresses` | the exact address of a stay (the area stays visible) |
| `contacts` | phone numbers and email addresses |
| `money` | prices paid, payment notes |
| `private_notes` | notes marked private, attachments |

Places, dates, times, areas and interests are what the agent needs to
help, so they are not in a class.

A **disclosure profile** is the set of classes an agent may see. The
agent's context is **built** from typed fields by the server
(tripsmith's "constructed, not copied"), so a class the profile excludes
is never written into the prompt. The model sees a stable placeholder
(`[booking ref 1]`) so it can still mention that a booking exists.

Defaults:

- **local agent**: every class, plus a fixed instruction: never put any
  of it in a search query, URL or tool argument;
- **cloud agent**: no class at all.

**The tripwire.** The server knows every private value in the trip. Each
call to one of Tabidachi's tools is checked: an argument that contains a
private value (normalized: case, spaces, separators) is refused, and the
refusal is shown in the agent panel. This is a hard guarantee for
Tabidachi's own tools and nothing more.

**The honest warning.** Agent settings and the agent panel always state
this: an agent that calls tools or reaches the web can leak whatever it
was shown, local or not. A local model with Tabidachi's tools is far less
likely to leak and is covered by the tripwire. An external agent with its
own web search is not covered by the tripwire at all, and its profile is
the only control.

**Free text is checked, not trusted.** Notes are not private unless they are
marked. A pattern scan (codes like `ABC123`, PNR shapes, card-like
numbers, emails, phone numbers) flags likely private values in unmarked
text when you save, and offers to move them into a private field. It never
moves them on its own.

## Lessons kept from tripsmith (do not relearn)

- The model never writes the itinerary document. It emits small typed
  operations (`deny_unknown_fields`) that are validated one by one; a
  batch applies partially and is repaired at most once.
- Prompts name nodes by short handles (`s2` stop, `d5` day, `d5i3` item),
  never by UUID. A test fails if any prompt rendering contains a UUID.
- Nothing is addressed by array position; every node has a stable id.
- Real types: `DATE`, `TIME`, `TIMESTAMPTZ`, `NUMERIC`, coordinates as
  `DOUBLE PRECISION`; time zones per stop and per transit end.
- Trip dates are nullable: "10 days, maybe April" is a valid state.
- One writer per trip (advisory lock per change), never held across a
  model call.
- Model calls: a long wait for the first byte (cold loads), a short idle
  timeout between bytes, no total deadline, Stop cancels for real.
- Ownership is a `WHERE` on every read; someone else's trip is a 404.
- Server sent events must be kept out of Traefik v3 compression.

## Stack and conventions

Same shape as Converge and CDRack server.

- Rust 1.100.1, axum 0.8, askama 0.16, sqlx 0.9 (runtime queries only),
  jiff 1 with `jiff-sqlx`, reqwest on rustls, Postgres 17, htmx 2.0.11
  vendored with its sha256 checked by a test. No Valkey.
- Crates: `tabidachi-core` (pure: domain, ops and their validation, quick
  add parsing, disclosure and context building, the tripwire, v1 import)
  and `tabidachi-server` (storage, web, agent loop, tools, MCP, CLI).
- `make dev`, `make test`, `make lint` (fmt, clippy `-D warnings`,
  `cargo deny`), `make image`, `make up`, `make down`, `make admin`,
  `make secret`; three compose files as in CDRack (dev, local build,
  `deploy/` example behind Traefik). CI on GitHub, image
  `ghcr.io/xblackbytesx/tabidachi` on a `vX.Y.Z` tag.
- First admin through the CLI; invites after that. Strict CSP: no inline
  script or style, no external hosts. Images (covers, idea photos, map
  tiles) are fetched by the server, stored or cached, and served from its
  own origin.
- Agent credentials sealed with XChaCha20 under `TABIDACHI_SECRET_KEY`.
- Sandbox: compile check, clippy and tests (embedded Postgres 17) only;
  containers and real providers are run by the owner.
- **Build and verify**: `make test` runs everything, including the
  `*_pg.rs` integration tests, which create and drop their own database
  under `TABIDACHI_TEST_DATABASE_URL` and print `SKIP` when it is unset
  (the dev compose file sets it). In the agent sandbox: a scratch
  `CARGO_TARGET_DIR` outside the repo (debug info and incremental off:
  the disk is shared and nearly full), zonky embedded-postgres 17 for the
  integration tests, Playwright's headless shell for the browser check.
  Delete all of it afterwards. Dev accounts: `make dev`, then
  `make dev-admin EMAIL=..` and `make dev-password EMAIL=..`.

## Design direction

Its own design system, built like CDRack's (decision 18 and 31 there):
semantic classes, tokens, cascade layers, themes that only redefine roles,
motion with `prefers-reduced-motion`, mobile first and intrinsic, a
`/design` reference page and a test that checks the template and
stylesheet rules.

- **Photography leads.** Trip and stop covers are large; a palette taken
  from each cover gives the stop its accent (the CDRack album accent idea),
  so each stop looks a little different.
- **The day is a timeline**: items with time, kind icon and travel time
  between them; a small map per day; booked items carry a quiet "booked"
  mark and a lock where private fields exist.
- **Calm by default**: edit controls appear on hover or focus (always on
  touch). Proposals are the only thing that asks for attention.
- **Prints well**: a print stylesheet (and so a PDF) and the share view
  use the same itinerary markup.

## Milestones

1. **Skeleton** (built 2026-12-14, see "Milestone 1"): workspace,
   Makefile, compose, CI, accounts (CLI admin, invites), the shell, the
   design system and `/design`.
2. **The itinerary by hand** (built 2026-12-14, see "Milestone 2
   (built)"): trips, stops, days, items, the in-place
   editor, quick add with place lookup, drag and move, covers and
   accents, the visual trip page, print.
3. **Bring trips in, take them out** (built 2026-12-14, see "Milestone 3
   (built)"): v1 JSON import, export, share links, the read-only
   `/api/v1` (choice 3), phrasebooks.
4. **Agents**: agent setup with declared facts, disclosure profiles,
   context building, the tripwire, the agent panel with context, Ideas
   and the Ideas board, the tools.
5. **Planning from nothing**: traveler profile, trip brief, the Sketch
   view (route and nights as a proposal), ghost item changes.
6. **Polish** (chosen 2026-12-14 by the owner: finish and smooth what
   milestones 1 to 5 built before adding features; built 2026-12-14, see
   "Milestone 6 (built)").
7. **Bounds, wishlist, draft** (the owner's idea, approved and built
   2026-12-15, see "Milestone 7 (built)"): start and end, fixed days, ideas for the
   whole trip picked Want or Not for us, then a drafted route with days.
8. **Confirmations and MCP** (moved from 7 on 2026-12-15; plan drafted,
   choices unanswered): paste or drop a booking confirmation; the MCP
   server for external agents.
9. **Travel**: today view, offline friendly share view, maps polish.

## Settled answers (2026-12-14)

The owner said "go with your recommendations". Settled, do not reopen:

1. **The product idea** is the travel agency desk (D): the agent only
   proposes (ideas and changes), you ask from a context, no interview.
2. **License: AGPL-3.0-or-later** (a network service, like CDRack server).
   `LICENSE` is the verbatim text; `deny.toml` allows only licenses
   compatible with it.
3. **Android**: the API follows v2's own model; no v1-shaped
   compatibility endpoint. `tabidachi-android` moves to the new API when
   it is next worked on.
4. **Repository**: v2 replaces v1 in the same GitHub repo
   (`xblackbytesx/tabidachi`) as a new major version, which is why the
   workspace version was `2.0.0-dev` until the release prep of
   2026-12-14 set it to `2.0.0` (see "Release 2.0.0 prep"). The owner
   tags the release.
5. **Maps**: OpenStreetMap tiles fetched and cached by the server (served
   from its own origin, so the CSP stays `img-src 'self'`); a self-hosted
   PMTiles file is a possible later option.
6. **Data model**: v2's own; v1 JSON only through a conversion (see "Data
   model" and "v1 import").

## Milestone 1 (built 2026-12-14)

What exists:

- **Workspace**: `crates/core` (`tabidachi-core`: `account` rules for
  email, password, names and themes; `secrets` shapes `tbi_` invites and
  `tbs_` sessions) and `crates/server` (`tabidachi-server`, binary
  `tabidachi`). Pins as in Converge: rust 1.100.1, axum 0.8, sqlx 0.9.1
  (runtime queries; tests wrap their dynamic database names in
  `AssertSqlSafe`), askama 0.16, jiff 1 with bundled tzdb, argon2 0.5,
  chacha20poly1305 0.10, htmx 2.0.11 (sha256 `d6fdc75f...f717`, checked by
  `tests/ui_rules.rs`). No reqwest yet: it arrives with the first outgoing
  call (cover images, milestone 2).
- **Accounts** (`users.rs`, `auth.rs`, `web/session.rs`, migration
  `0001_accounts.sql`): `tabidachi create-admin <email>` then
  `set-password` (stdin), no open registration; one-time invite links
  (7 days, hash only, claimed in one transaction); Argon2id; sessions as
  SHA-256 of a 256-bit cookie (`HttpOnly`, `SameSite=Strict`, `Secure`
  unless `TABIDACHI_COOKIE_SECURE=false`, 30 days); login throttling per
  address and per email (`limits.rs`, from Converge); disabling ends
  sessions at once; the last admin cannot demote or disable themselves.
- **Config**: `DATABASE_URL`, `TABIDACHI_SECRET_KEY` (required from the
  first start; `crypto.rs` seals with XChaCha20-Poly1305 bound to row and
  column, used from milestone 2), `TABIDACHI_PUBLIC_URL`,
  `TABIDACHI_BEHIND_PROXY`, `TABIDACHI_BIND`, `TABIDACHI_COOKIE_SECURE`.
- **Web**: boosted pages (`hx-boost` on the body); a refused action
  answers with a notice retargeted to `#flash` (`hx-push-url: false`),
  and the guard wraps it in a page for requests without script; Origin
  check on every write; strict CSP; assets embedded with ETags and
  `no-cache`. Pages: Trips (the welcome until milestone 2), Settings
  (profile, look, password), People (admin: accounts, roles, invites),
  `/design`. Users pick a look: follow the device (default), dark or
  light (`users.theme`, written as `data-theme`, no script).
- **Tests**: 19 unit tests, `tests/ui_rules.rs` (7: every template class
  is styled, no utility classes, nothing the CSP blocks, the two light
  blocks identical and complete, a swatch rule per design role, htmx as
  vetted), `tests/accounts_pg.rs` (7, the real router against Postgres:
  sign in and out, invites, taken emails, lock-out guards, settings,
  cross-site refusal, the no-script error page).
- **Checked in headless Chromium** (2026-12-14): every page at 390 and
  1440 px, dark and light: nothing wider than the viewport, no console
  errors, no CSP violations; plus the invite flow, Cancel on the Disable
  confirm, a refused form keeping its URL, and boosted navigation with
  Back. `cargo deny` was not run in the sandbox (no disk for a source
  build); CI and `make lint` run it.

## Milestone 2 (built 2026-12-14)

All nine steps of the plan below are built; where the code differs from
the plan, the differences are listed here and the plan is kept as written.

What exists:

- **Core** (`tabidachi-core`): `trip` (the snapshot: stops, days, items,
  legs, stays, bookings), `ops` (every edit as a validated `Op`, applied
  all or nothing; the day flow from nights; sort keys with a gap of 1024;
  `diff` into changed rows), `quickadd` (the quick-add line), `private`
  (classes, masking), `color` (OKLab accents fitted to WCAG AA against
  both themes; `THEMES` is checked against `app.css` by a test).
- **Store** (`0002_trips.sql`, `trips.rs`): one advisory lock per trip,
  per-row versions (a stale form is refused), soft deletes kept 24 hours
  for Undo, private values sealed per row and class, a journal of ops in
  `trip_changes` (never private values). Covers are set outside the ops
  (`trips::set_cover`, same lock and journal).
- **Pages** (`web/trip.rs`, `web/tripview.rs`): the trips list (coming
  up, dates open, past), the trip page (head, route strip, stops with
  banner and stay card, days with timeline and quick add, the way home),
  the sheet (a plan, a stay, a cover), Undo in the notice, drag and the
  Move menu for plans, Earlier and Later for stops.
- **Places** (`geo.rs`): Nominatim on request only (the Search button),
  one search a second, answers cached a day, no redirects; a plan's
  search is biased to its stop's area. Choosing a place stores it once
  per person and OSM object, with its zone from `tzf-rs`; a stop without
  a zone is offered its place's zone ("Use it"), never given it silently.
- **Covers** (`covers.rs`, `images.rs`): see the differences below.
  Pictures are decoded (JPEG, PNG, WebP only, 15 MB and 40 megapixels at
  most), turned upright, re-encoded as JPEG at 640, 1280 and 1920 px, and
  served from `/images/{id}/{width}` to their owner only. A picture no stop
  uses is deleted with its files.
- **Maps** (`maps.rs`): a map per stop (the stop as a ring, the stay,
  every plan with a place as a dot) and per day (plans with a place
  numbered in timeline order, joined in that order). Tiles cached 30 days
  under `data/tiles`, at most two connections, at most 24 tiles a
  picture; pictures are drawn on request from the cache and linked with a
  key of their contents, so browsers keep each version for good. The
  timeline node of a plan on the map shows the marker's number.
- **Print** (`@layer print`): the itinerary without controls, in the
  light theme, covers and maps included, days kept whole.
- **Config** (new): `TABIDACHI_DATA_DIR` (default `/data`; the server
  refuses to start when it is not writable), `TABIDACHI_NOMINATIM_URL`
  (default the public Nominatim, empty turns search off),
  `TABIDACHI_COVER_SEARCH` (default on), `TABIDACHI_PEXELS_KEY`,
  `TABIDACHI_TILE_URL` (default OpenStreetMap's tiles, empty turns maps
  off). The image creates `/data` for uid 1000; the compose files mount
  it.
- **Tests**: 31 core unit tests, 28 server unit tests, and against
  Postgres `trips_pg` (6), `trip_web_pg` (4), `places_pg` (2, a stand-in
  Nominatim: what is sent, the cache, the zone offer), `covers_pg` (1:
  owner only, metadata stripped, files collected), `maps_pg` (2, a
  stand-in tile server: numbers, cache, owner only, maps off);
  `ui_rules` (8, plus the accent numbers against the CSS).
- **Checked in headless Chromium** (2026-12-14): a made-up Japan trip
  built through the UI (stops, quick add, a stay with a booking
  reference, Reveal, drag, Undo, place search against the real
  Nominatim, covers from the real Wikipedia and Commons, maps from the
  real tiles), at 390 and 1440 px in both themes, and printed: nothing
  wider than the viewport, no console errors, no CSP violations.
  `cargo deny` was not run in the sandbox.

Differences from the plan (2026-12-14, with the reason):

1. **No `tests/demo_seed.rs`**: the browser check builds its demo trip
   through the UI instead, which tests more.
2. **Stops move by Earlier and Later only**; drag is for plans. A stop
   banner is too large a drag handle on a phone.
3. **Place search needs script**: without it the Search button returns
   the bare results fragment. Choosing and clearing work without script.
4. **Covers**: in order, the lead photo of the place's English Wikipedia
   article (free licenses only; it is usually the place's best-known
   view), Pexels with a key, then a Wikimedia Commons search. **Unsplash
   is not offered**: its API terms require hotlinking its image URLs, and
   everything here is served from our own origin. Instead of a search
   grid the sheet shows the current photo with "Find a photo" and
   "Another one" (one at a time, the stop's name or place as the query),
   upload and remove. New stops look their photo up in the background, so
   a page never waits on a photo site. Covers belong to stops; the trip's
   own cover is its first stop's (no `trips.cover` column). JPEG only,
   no WebP output.
5. **Maps**: transit endpoints are not drawn (a leg has no coordinates
   yet); check-in rows carry no number (the stay is on the stop map).
   Marker numbers are white on the accent while that reaches 3:1, else
   black, in the picture and in the timeline alike. The map credit links
   to Settings, About (templates hold no external URLs, `ui_rules`).
   Rendered maps are not stored, only tiles; the tile cache has no size
   cap yet.
6. **Printing in the light theme takes script** (`beforeprint`); without
   it a dark look prints dark.
7. **Templates**: askama renders nothing for a block of an included
   template rendered on its own, so `_head.html` and `_itinerary.html`
   are separate templates rather than blocks of `trip.html`.
8. **Dev builds optimize the image crates** (`[profile.dev.package]`):
   unoptimized, a cover took minutes to decode and encode.

## Milestone 3 (built 2026-12-14)

All seven steps of the plan below are built; where the code differs from
the plan, the differences are listed here and the plan is kept as written.

What exists:

- **Core**: `document` (the trip document, `deny_unknown_fields`,
  `from_trip` and `build`), `import_v1` (v1 JSON to a built trip, read
  value by value), `build` (what both produce: the trip built through
  the ordinary ops, the ops for the journal, new places, private values,
  phrasebooks, and the `Report` with its lines and suggestions),
  `private::scan` (likely private values in notes), `extras` (the
  phrasebook, validated and capped), `secrets` prefixes `tbv_` and
  `tbt_`. Fixtures in `crates/core/fixtures/v1/` (made up: `kansai.json`
  as v1 wrote it, `loose.json` as its LLM prompt did) with their expected
  reports beside them (`*.report.txt`; `UPDATE_GOLDEN=1` rewrites them
  after a deliberate change).
- **Store** (`0003_exchange.sql`): `imports`, `trip_shares`,
  `api_tokens`, `extras`, `places.address`. `exchange.rs` stages an
  import (sealed, AAD id + `/import`, 24 hours, ten open per person),
  writes a built trip in one transaction (an OSM place the person has is
  reused, zones from `tzf-rs`, journaled as `import`) and builds
  documents. `shares.rs` and `api_tokens.rs` keep links and tokens as
  SHA-256 only, mark last use at most once a minute, and treat revoked,
  expired and unknown alike.
- **Pages**: Import a trip (from the trips list: a file or pasted text,
  the read-only preview beside the report, "These look private"
  checkboxes, copy or replace for a trip you have, Cancel, earlier
  imports with their reports). Download and Share in the trip's head;
  the share sheet (who it is for, how long, the classes it shows; the
  link shown once; Revoke). API tokens in Settings. The phrasebook
  section on the trip page, the share view and paper.
- **The share view** (`/s/{token}`): the itinerary through the same
  templates with a read-only `Surface` (no forms, no sheets, chips show
  values masked or, for the link's classes, in the clear), covers and
  maps under `/s/{token}/…`, `noindex`, `no-referrer`, `no-store`.
- **The API** (`api.rs`, `docs/api.md`): GET only, bearer tokens only,
  JSON errors, `nosniff`, `no-store`. Share views and the API share one
  throttle per address (240 requests a minute).
- **CLI**: `tabidachi import-v1 --check FILE` prints counts and report
  kinds only, needs no database.
- **Tests**: 40 core unit tests (round trip, both fixtures against their
  reports, loose values, the scan), 31 server unit tests, and against
  Postgres `exchange_pg` (3: import with preview and report, export with
  and without private values, re-import as a copy and in place, share
  links signed out, revoke and expiry, other people) and `api_pg` (1:
  tokens, scopes, 401/404/405, the share document, revoke), besides the
  milestone 2 suites; `ui_rules` (8).
- **Checked in headless Chromium** (2026-12-14): the v1 fixture pasted,
  previewed, imported with a suggestion moved, a share link made and
  opened signed out, a token made, at 390 and 1440 px in both themes,
  and the share view printed: nothing wider than the viewport, no
  console errors, no CSP violations. Maps, place search and covers were
  off for this run (no outbound calls). Japanese phrases showed as boxes
  only because the sandbox has no CJK font. `cargo deny` was not run in
  the sandbox.

Differences from the plan (2026-12-14, with the reason):

1. **Module names**: `import_v1` and `build` in core instead of
   `import::v1`; the report and the built trip are shared with the v2
   document import, so they live in `build`.
2. **Neighborhood**: v1's accommodation neighborhood becomes "Staying in
   …" in the first day's notes, not the stay place's area: v1 stays have
   no coordinates, so there is no place to give an area.
3. **Endpoints without coordinates** are named by the leg only (no note,
   no place); a plan with coordinates but no location gets a place named
   after the plan.
4. **A replaced trip keeps its row** (title, shares, covers' images stay
   the person's) and loses its stops, days, plans, private values and
   extras; the import is one write, so it is all or nothing.
5. **v2 imports carry no suggestions**: a document's notes are as their
   owner left them. Cover credits in a document are not applied; every
   stop looks its photo up again, as the plan says for v1.
6. **The trip document gains `cover.image`** (optional, ignored on
   import), so API clients can fetch a cover through
   `/api/v1/images/{image}/{width}` or a share link.
7. **`/api/v1/share/{token}` needs no bearer token**: the share link is
   the credential, which is what an app opening a link has.
8. **After Import, Cancel and Revoke token** the answer is a full
   navigation (`hx-location`, `web::go`), so the address bar never holds
   a POST-only address; a new token is shown in place with
   `hx-push-url: /settings`.
9. **Phrasebooks are folded per language on screen**; `app.js` opens
   them for printing (without script they print folded).

## Release 2.0.0 prep (2026-12-14)

Asked for after milestone 4 ("prepare for a first release"; milestone 5
waits until the desk has been used on real trips).

- **Migration review** of 0001-0004 against the code: every enum's
  strings match their CHECK lists, the AAD comments match the sealing
  code, emails are stored lowercase, a resumed run respects one running
  run per trip. Findings went into a new `0005_release.sql` instead of
  edits, because an instance that already ran 0001-0004 would refuse to
  start on changed checksums: indexes for the foreign keys deletes
  cascade through (`days.stop`, `items.day`, `bookings.trip`,
  `imports.trip`, `ideas.item`, `proposals.run`). Left as they are: the
  unused `'unsplash'` value in `images.source` (harmless), and
  `trip_changes` growing with the trip (it goes with the trip).
- **Expired import previews** were removed only when someone staged the
  next import; `exchange::sweep` now runs at start and hourly too, since
  the sealed file holds the upload's private values (tested in
  `exchange_pg`).
- **Docs**: `CHANGELOG.md`, `docs/moving-from-v1.md` (pin v1's image, a
  new database, export and import per trip, what does and does not come
  across), the README's status, the deploy README's pointer for v1
  users, the agent tool settings in `.env.example`.
- **Dev stack name** (found on the owner's first `make dev`): the dev
  compose file had no `name:`, so Compose called the project after its
  folder, `docker`, and shared `docker_db-dev`, `docker_target` and
  `docker_cargo-registry` with other projects' dev stacks (the database
  was another project's, so role `tabidachi` did not exist, and
  `make reset` would have wiped it). It is `tabidachi-dev` now.
- **Version** `2.0.0` in `Cargo.toml` (the release workflow requires the
  tag to match).

Still the owner's before tagging `v2.0.0`: pin any v1 deployment (both
versions publish `latest` to the same image), a `workflow_dispatch` run
of the release workflow for a `ci-test` image to try on a staging
instance, CI's `cargo deny`, the exit criteria of milestones 2-4, and the
CHANGELOG's date.

## Calm trip view (built 2026-12-16)

Built from "Calm trip view plan", every choice as recommended.

- **Ideas for a stop** leave the Days view. The stop's tools show a chip,
  "3 ideas", that opens the column (the overlay below 72rem) on the stop's
  panel: "Ideas for Kyoto" above the ask form, as compact cards (a
  thumbnail, title, kind, time, tickets, why in three lines) with Put on,
  Keep for later and Dismiss; a card drags from the column onto a day.
  The whole trip's panel lists "Ideas waiting" by stop.
- **Proposals wait in the column**: "Waiting for you" (`#desk-waiting`)
  in every panel, with the summary, where the dashed changes show (links
  to Days or Route), what could not be used or was left out, Accept all
  and Dismiss. No bar in the trip on any tab. The folded rail counts the
  open changes (`#desk-count`); below 72rem a floating button
  (`#desk-pill`, "2 proposed changes") opens the overlay while it is
  closed. Every itinerary answer sends all three out of band, so a
  dashed change accepted in its day updates them.
- **One card per decision**: idea decisions take `?from=desk|wish|shelf`
  and an HTMX answer is that card again (Want, Keep, a restored card), or
  a one-line stub with Undo when it left that list (Maybe, Not for us,
  Dismiss, Back to the list, Want from the shelf; Put on says the day and
  has no Undo). Out of band: the itinerary for the column (the plan on its
  day, the chip's count), the totals and map for the Wishlist, the shelf's
  count for the shelf. The lists re-sort the next time the tab opens.
  Without `from` (no script) decisions answer as before. app.js eases a
  card's height to its stub and back (not with reduced motion).
- **Undo** puts the idea back where it was: Not for us on the shelf goes
  back on the shelf, a dismissed wanted idea is wanted again
  (`set_status` now allows dismissed to kept or maybe).
- **More** is a `popover` in the top layer under its button: CSS anchor
  positioning where the browser has it, app.js placement elsewhere (closed
  on scroll there). **Title and dates** opens in the editor sheet
  (`GET /trips/{id}/head`, `?head=1` without script); saving closes it.
- Requests from outside the itinerary (the column) carry the tab
  (`tabidachi-tab`, app.js), so an answer keeps the tab. When an ask ends
  with the overlay closed, the column at rest is fetched again, so its
  count and "Waiting for you" are current.
- **Tests**: `desk_pg` checks ideas in the column and not the trip, the
  stop chip and "Ideas waiting", card and stub answers with Undo from the
  column, the Wishlist and the shelf, "Waiting for you" and its counts,
  and the empty out-of-band trio after Accept all; `trip_web_pg` the
  popover and the head sheet. 137 tests; clippy clean.
- **Checked in headless Chromium** (2026-12-16) at 1440, 1024 and 390 px
  with a scripted Hermes that answers with ideas, day changes and Wishlist
  ideas: Dismiss in the column moved the trip by 0 px; Undo, Put on and a
  drag from the column; More and the head sheet left the head's height
  unchanged, More inside the screen at 390; the rail count, the floating
  button and the overlay with "Waiting for you"; one dashed change
  accepted, then Accept all; on the Wishlist, Maybe to a stub, Undo, Want
  in place. Nothing wider than the viewport, no console errors.

Differences from the plan:

1. In the Centered single column a stub is shorter than its card, so the
   cards below it rise (172 px in the walk), eased over 220 ms rather
   than jumping; with Full width the row's other cards hold its height.
2. The v1 options question ("Turn v1 options into ideas") stays above
   the itinerary: it is a one-time question about an import, not an
   agent's suggestion.


## Release 0.1.0 prep (2026-12-16)

The first public release. Nothing was ever tagged, so the owner chose to
start the rewrite's own version numbers at 0.1.0 (v1 ended at 1.9.1):
the changelog's 2.0.0, 2.1.0 and 2.2.0 sections are one 0.1.0 section,
and the docs say the numbers restart. The history was kept; on
2026-12-16 every commit was re-created with the owner's configured git
identity as author and committer (trees, messages and dates unchanged).

- **Name**: public files say `tabidachi`, never a folder name; versions
  tell 1.x from this app ("Tabidachi 1.x", "from 0.1.0 on").
- **Screenshots** (`docs/screenshots/`) come from `make screenshots`:
  `docker/docker-compose-screenshots.yml` runs a throwaway server, the
  canned agent `demo/agent.py` (enough of the Hermes API, standard
  library only) and a Playwright shooter (`demo/screenshots.py`) that
  seeds two Japan trips through the server's own pages. Covers and maps
  are fetched live, so the server needs the internet; Wikimedia answers
  bursts with 429, which the seed retries for covers (idea photos just
  stay empty). Roboto (condensed faces removed) and Noto CJK, at 1.5x.
- **Deploy example**: the database container gets only its own three
  variables; the app's `DATABASE_URL` is built from them; `PUID:PGID`
  with a `nocopy` data volume; no Traefik middlewares of the owner's
  own (they would not exist elsewhere); `deploy/.env.example` is the
  deploy file, the root one is for `make up` only.
- **CI**: release.yml calls ci.yml (`workflow_call`) instead of a copy;
  the tag must match the workspace version and have a CHANGELOG section,
  which becomes the release notes. Current action majors, rust-cache,
  read-only default permissions, and a step that parses both compose
  files. cargo-deny stays pinned at 0.20.2.
- **Licenses**: `tzf-dist` (the time zone boundaries) is `MIT AND
  ODbL-1.0`; deny.toml allows ODbL for that crate only. It was there
  from the first commit, so `cargo deny` had never passed before.
- **Secret key** (0.1.1): `TABIDACHI_SECRET_KEY` stays base64 only, one
  way to write it (owner's choice, after accepting hex was tried and
  rolled back). The owner's first deploy used `openssl rand -hex 32`,
  which reads as 48 bytes; a rejected all-hex key now gets a "looks like
  hex" error naming `openssl rand -base64 32`. Valid base64 is tried
  first, so no good key is ever misread.
- **Text is cut by characters** (0.1.1): a real 1.x export panicked the
  import (`private::scan` took `w[..2]` of a lone em dash), which the
  proxy showed as a 502. Fixed there, in `color::parse_hex` and in
  `replace_caseless` (per-character widths, not equal totals); byte
  slices are only taken at `find` offsets or after an ASCII check.
  `CatchPanicLayer` turns any handler panic into the 500 page. The 1.x
  format and the database were not changed.
- **Plain writing** (0.1.1, owner's request): the desk rules gain "How
  to write": no em or en dashes as punctuation, no stock travel copy, no
  exclamation marks or emoji. Asked in the prompt only; agent text is
  never rewritten. A test keeps dashes out of the prompt itself.

## Trip layout (built 2026-12-16)

Built from "Trip layout plan", every choice as recommended, plus Preview.

- **Store**: `0010_layout.sql` adds `users.desk_open` (default true) and
  `users.trip_width` (`centered` by default, or `full`).
- **The agent column** (`_desk.html`, `#desk`): on a trip page the ask
  panel lives in its own host, apart from `#sheet` (the editors). At rest
  it shows the ask going on the trip, else the tab's panel (Wishlist,
  Route, the whole trip on Days); switching tabs refreshes it
  (`hx-select-oob`). Every ask link and panel form targets `#desk`
  (outerHTML). From 72rem it is a sticky column (26rem) beside the trip;
  its close button folds it (`POST /trips/{id}/desk`, remembered) into a
  3rem rail with an Ask button and a dot while an ask is working or
  waiting. An explicit ask shows the column even when folded, without
  changing the saved choice. Below 72rem the panel is the old overlay
  (bottom sheet on a phone), shown only when asked for; its close and
  Escape put it to rest. When a run ends the column is fetched again
  unless its overlay was closed.
- **Centered or full**: a toggle beside the view tabs (from 56rem; `POST
  /trips/{id}/layout`) and both switches in Settings, Look (`POST
  /settings/layout`). Centered puts the head, tabs and days in one 48rem
  column, days one under another; Full is the old width and day grid.
- **Preview**: `GET /trips/{id}/preview`, a Preview button on the trip
  head. The share view's markup for the owner (no tabs, tools, ideas,
  proposals or Maybe; private values masked in chips as on a share link;
  the owner's own maps and covers), the account's theme and width, and a
  bar with Back to the trip. Print stays in the head, as on a share link.
- **Tests**: `desk_pg` checks the column at rest and open by default,
  fold and its memory, an ask showing it while folded, the width switch
  and the Settings form, and the preview without tools, ideas, proposals
  or the column (and refused to others). 137 tests; clippy clean.
- **Checked in headless Chromium** (2026-12-16) at 1440, 1024 and 390 px
  against an imported trip and a scripted Hermes: the column at rest and
  with a run streaming, folded with the dot, Full folded and open, the
  choices kept after a reload, the preview; at 1024 and 390 the overlay on
  Ask and closed again. Nothing wider than the viewport, no console
  errors. Found and fixed on the way: long presets widened the column, and
  the preview kept the column's grid.

Differences from the plan:

1. The rail's Ask button opens the column with the tab's panel; asks on a
   stop, a day or a plan open it with theirs.
2. The width toggle is hidden below 56rem, where both look the same.
3. Preview masks private values, as a share link does; reveal them in
   the editor.

## Stuck asks (built 2026-12-16)

Built from "Stuck asks plan", every choice as recommended (approved
2026-12-15): a Hermes run is followed again after a restart and after a
dropped stream, and the refusal offers "Stop it and send mine". No new
deadline anywhere: what ends a wait is Hermes saying the run ended or that
it no longer knows it.

- **Store**: `0009_remote_run.sql` adds `agent_runs.remote_run` (Hermes's
  run id, saved as soon as Hermes starts it) and `remote_status` (Hermes's
  word when last heard: `queued`, `running`, `waiting_for_approval`,
  `stopping`, `completed`, `failed`, `cancelled`, `interrupted`, or `gone`).
- **Hermes client**: `status` reads `GET /v1/runs/{id}` (404 is `gone`).
  `follow` asks for it after `Waits::status_every` (60 s) with no event
  (keepalives are not progress), and when a connection drops or stays
  silent; while Hermes says the run goes on it connects again after
  `Waits::reconnect` (10 s) with `Last-Event-ID`, skipping events already
  seen. "Hermes went quiet" no longer fails an ask. A 429 on start reads
  "Hermes is running as many asks as it takes at once (...)".
- **Hermes always hears the end**: an ask that ends any way but done
  (Stop, an error, an answer that does not read) sends Hermes Stop for a
  run it may still hold, then stores Hermes's answer. At start
  (`settle_all`) and whenever a trip is opened (`settle`), an ask a
  restart left running follows its Hermes run again from the start of its
  replay; other asks a restart left behind fail as before.
- **The panel**: a running ask shows "Working 1 h 12 min · last progress
  40 min ago: Hermes used web_search" and Hermes's word ("Hermes says it
  is running."), rendered again at least every 30 s. After Stop or a
  failure, an ask whose run Hermes still holds says so ("Hermes has not
  let go of this run yet. Hermes is stopping it. It may be inside a model
  call; if it stays this way, restarting Hermes ends it.") with **Check
  again**; once Hermes lets go after a Stop: "Hermes stopped it too."
- **The refusal**: a new ask while another runs on the trip shows that
  ask in the panel the new one came from (where it was asked, when, its
  progress line and Hermes's word) with **Stop it and send mine**, **Stop
  it** and **Open it**; the typed words stay in the box.
- **Hermes is full**: an ask refused with a 429 lists, under "What Hermes
  still runs for you", this person's asks on that agent Hermes still
  holds (asked of Hermes now), each with Stop; runs started elsewhere
  cannot be listed, and the panel says so.
- **Tests**: `desk_pg` gains `stuck_asks_are_seen_stopped_and_followed_again`
  against a stand-in Hermes that hangs, holds a stopped run, forgets a
  run, drops a stream halfway, answers 500, refuses with 429, and keeps a
  run across a simulated restart. 137 tests in all; clippy clean.
- **Checked in headless Chromium** (2026-12-16) against a scripted Hermes
  at 1280 and 390 px: the progress line and Hermes's word after a quiet
  minute, the refusal on the draft panel, Stop it and send mine, the held
  run with Check again; nothing wider than the viewport, no console
  errors.

Differences from the plan:

1. Check again also shows after a failure, not only after Stop: Tabidachi
   stops Hermes's run then too.
2. The refusal also offers **Open it** (the panel of the ask in the way).
3. A run followed again after a restart is checked against the trip as it
   is then; an answer that names what changed meanwhile is refused per
   item, as any answer is.
4. Model endpoints gain the progress line and the refusal; their streams
   cannot be resumed, so a restart still fails them, as before.

## Milestone 7 additions (built 2026-12-15)

Built from the plan below, every choice as recommended, with one change
the owner asked for when approving: Maybe is **not a taste signal**. The
owner wants several rounds of fresh ideas to pick from, with no guessing
at their taste, so:

- Maybe tells the agent only "liked, kept for later; do not offer it
  again" (the plan's "no more of the same sort" is dropped).
- One rule for every round: nothing already on the board, whatever its
  status, nor near copies of it; each round brings different things.
- Not for us means "not this, nor close copies", not a downvote of its
  kind. No weighting or rating anywhere. To rule a kind out, the brief's
  "Rather not" says so in words; "More like the ones I want" asks for
  more of a kind.

Differences from the plan:

- The brief's party is `adults`, `children` (ages, as before) and a new
  `children_count`, kept only when it says more than the ages. The form
  fields are Adults, Children (a number) and Ages; the brief sheet's old
  "Children's ages" field is now those two. "2 adults and 2 children (9;
  other ages not given)".
- The Who row saves through `/trips/{id}/party`; the rest of the brief
  stays.
- Without an agent's group the fallback is the kind alone ("Sights",
  "Activities"), not kind and area. Labels match without case. Headings
  show only with more than one group.
- The shelf is compact rows (Want, Back to the list, Not for us), folded.
- "Put the other N in “group” on Maybe" moves them in one statement; its
  Undo returns those put on Maybe last together (same `decided_at`).
- Notices can carry a labeled action (`after_desk_offer`); a long one
  wraps under the message.
- "Maybe nearby" shows on a day under five hours of plans, for Maybe
  ideas within 30 km of its plans or its stop (at most two, nearest
  first), with Put on. Not on the way home.
- Migration `0008_maybe.sql`: status `maybe`, `ideas.group_name`.
- **Nice to see** (asked by the owner the same day, built without a plan:
  small and clear): the brief gains `nice_to_see` beside `must_see`. The
  agent is told must-sees are firm (plan around them, say when one cannot
  fit) and nice-to-sees are wishes (in when they fit, fine to leave out);
  a wishlist ask offers both as ideas when they are not on the board. A
  line in both lists stays a must-see. Neither is checked by the draft
  rules: free words cannot be matched to ideas reliably. Asked on the
  start form and in the brief sheet; shown in "What you know already",
  edited through "Must and nice to see" (the brief sheet).

## Milestone 7 (built 2026-12-15)

Built as planned, every choice as recommended; the plan below is kept as
written. Where the code differs, it is listed here.

- **Bounds live in the trip, not new tables.** The start is the trip's
  `home` (as before), the end a new `trips.end_place`; the last day is
  `brief.ends` and fixed days are `brief.fixed` (date, nights, place,
  what; at most 8, at most 30 nights each), all journaled through
  `SetTrip`. No `trip_fixed` table and no `start_place` column.
- **Fixed days are added on the Wishlist**, in its "What you know
  already" panel (Dates, Where it starts, Where it ends, Add a fixed
  day), not on the start form. The start form asks where, starts in and
  first day, ends in and last day, must-sees; "No dates yet?" keeps
  nights and when.
- **A town the search does not find** (or no place search on the
  instance) is kept in the brief's notes ("Ends in Calgary."), since a
  place needs coordinates.
- **Start and end are not stops**, so no change can move them; the
  context tells the agent the route begins near the start and ends near
  the end, and Route shows "Ends in X" (or "Back to home").
- **Fixed days in a draft** use handles `f1`, `f2`: `add_stop {fixed}`
  takes the name and nights from the fixed day and adds a held stay
  named after "what"; `add_plan {fixed}` adds a booked plan. A day of a
  stop the draft adds is `n1.2` (second day of `n1`); those plans are
  bound to the real day ids at accept.
- **Draft checks** run on the whole draft applied to a copy: a fixed day
  not kept, no start date with fixed days, or total nights other than
  the bounds give "The draft was not saved" and one repair turn. Wanted
  ideas neither placed nor in `left_out` get one repair too; after it
  they are saved as left out, "the agent gave no reason". A day over
  about nine hours refuses that one `place_idea`, not the draft. A draft
  may hold 60 changes (other proposals 20).
- **Not built:** a draft on a trip that already has stops is not limited
  to adding (the ordinary refusals still protect stops with plans); the
  wishlist without map tiles is one numbered list, wanted first, not
  grouped by area (the areas are in the agent's context only);
  must-sees stay in the brief, not as cards.
- **Presets**: Wishlist "Ideas along the way", "More like the ones I
  want", "Day trips from {first fixed place}", "Something for a rainy
  day"; Draft "Build a draft from the ideas I want", "Build a slow draft:
  fewer hotel changes".
- **Also**: an idea placed by a draft is `placed`; the Wishlist head
  counts "N on the days". A trip idea's place is searched near the
  bounds (within 400 km). The context of a stopless trip gives its dates
  from the brief's last day. Trips without stops open on the Wishlist.

## Milestone 6 (built 2026-12-14)

All twenty findings of the plan below are closed and both choices are
built as recommended; where the code differs from the plan, the
differences are listed here and the plan is kept as written.

What changed:

- **Trips page**: with trips, a short head ("Where to next?") and New
  trip; the two start forms (`_start.html`) open in a sheet from `?new=1`,
  which htmx fetches and selects. Without trips, the hero, the forms and
  the empty state as before.
- **Trip head**: Title and dates, Ask, Share, and More (Download with its
  private-values box, Print, Delete trip). An open editor or menu in the
  head takes its own line. Print closes the menu first. Share pages keep
  their lone Print.
- **Design system**: short hints ride on their label's line
  (`.field-name`); field rows align their inputs; radios sit in their own
  column (`.choice` is a grid, its hint under the label); stacked forms
  stop at 44rem; an icon that starts a link in running text stays on its
  line; panels one after another get a gap; `.toggle-chips` for many
  short checkboxes. `/design` shows a field row, choices and toggles.
- **Sheets and cards**: Copy on a new share link and a new API token;
  journeys ask their departure only in the leg (a form without `start`
  leaves the plan's start as it is); the plan sheet's Ask is an icon in
  its head; idea cards have the day select and one Put on.
- **Words**: day ghosts read "Name this day: Temples, slowly", "Clear
  this day's name", "New notes for this day"; a renamed plan says
  "renamed"; "Canceled".
- **Route, Settings, People, agents, errors**: no bare "Home" row at the
  end of a route without a home; Settings says when place search is off;
  interests as toggle chips; your own People row has no role or access
  buttons and shows the email once; a second agent with the same name
  (any case) is refused; error pages for plain requests have the sign-in
  card's horizon, mark and a heading per status ("Nothing here", "Not
  open to you", "A moment, please", "Something went wrong", "That did not
  work").
- **Tests**: 130, with new assertions in the existing suites: the trips
  page with trips and its New trip sheet, More in the head, the error
  page heading, the duplicate agent name, the day ghost wording.
- **Checked in headless Chromium** (2026-12-14) with the same walk as the
  review (`polish_tour.py`, every page and sheet at 390 and 1440 px in
  both themes, plus New trip and More by click): nothing wider than the
  viewport, no console errors besides the not-found page's own 404, no
  CSP violations. Place search and maps were off.

Differences from the plan (2026-12-14, with the reason):

1. **Only short hints moved onto the label's line**; sentences ("At least
   10 characters.") stay under it, where they read better.
2. **Error pages got a heading for every status**, not only not found:
   the same page serves them all.
3. **The route's last row is dropped without a home** rather than
   renamed: "Home not set" at the top already says it.
4. **Open menus in the trip head take their own line** (found in the
   second walk: More ran past the hero's edge on a phone).
5. **"Canceled" is the label only**; the stored and exported value stays
   `cancelled`, so files and v1 imports keep working.
6. **The wording read-through found no "item" in visible text**; it
   changed only the day ghosts, "renamed" and "Canceled".

## Milestone 5 (built 2026-12-14)

All six steps of the plan below are built; where the code differs from
the plan, the differences are listed here and the plan is kept as written.

What exists:

- **Core**: `brief::Brief` (where, nights or a range, when, adults,
  children's ages, must see, avoid, notes; `cleaned()` caps and dedupes,
  `fits()` allows a range or about N within 10% or one night);
  `Trip.brief` and `Trip.home`; `SetTrip` sets both (journaled); the
  route changes `add_stop`, `set_nights`, `move_stop`, `remove_stop` in
  `agent::proposal`, with `n1`, `n2` handles for added stops and
  `Planned.needs` (the positions of the adds a change uses);
  `Focus::Route`; `agent::km` and `km_text` (straight line, rounded the
  way people say it); `context::anchor` (a stop's stay, else its place,
  else the median of its plans' places) shared with the server.
- **Context**: the brief after the trip line, home as its town only,
  "no stops yet" for an empty route, each stop with its plan count and
  the distance from the previous stop (or from home).
- **Store** (`0006_brief.sql`): `trips.brief`, `trips.home`,
  `users.home`, and `route` added to `agent_runs.focus_kind`.
- **Web**: Route and Days tabs (`?view=route|days`); a trip with no
  stops opens on Route. The Route tab: totals against the brief, the
  brief's lines, the route map (home, numbered stops, lines, home), the
  stops with nights minus and plus, Earlier, Later, Add after, Remove
  (with Undo), and home for the trip. The brief sheet. Home in Settings.
  "Not sure where yet? Plan it with an agent" on the trips list.
  Route proposals as dashed stops and marks; Days shows a bar pointing
  to Route.
- **Tests**: core (route changes with handles, dependencies and
  refusals; a blank trip gets a route; briefs and a street-level home in
  the no-UUID and no-excluded-value sweep over every focus), server (a
  route from a brief end to end against the stand-in model, the brief
  never on a share link or its document).

Differences from the plan:

- **The brief opens from the Route tab** ("Write a brief" / "The
  brief"), not from the trip head; the head already has six actions.
- **Totals read "3 stops · 10 nights"** with "Fits the brief: about 9
  nights." or "The brief asks for about 9 nights." beside them, rather
  than "13 of about 14 nights".
- **A change that would drop a day with plans is refused when it is
  proposed**: the proposal is checked against a working copy with the
  applier, so the applier's reason ("still has plans") is listed under
  "could not be used". A change that stops fitting later (the trip
  changed after the proposal) shows "No longer possible" on its mark.
  Both meet the exit criterion's intent: never applied.
- **A new stop's place** is looked up by name without a viewbox, and the
  match nearest the route (or home) is kept; a stop can be far from its
  neighbors, so there is no distance fence as for plans. Its time zone
  comes from the place.
- **Home reaches agents as its town only** (the place's area, else its
  name), not area and country; its position only to about 10 km, for
  distances.
- **Share links leave out home too**, not only the brief.
- **The trip document's field is `home_place`**: `home` was already the
  way-home day.
- **Proposed nights are capped at 60 per stop** (`MAX_STOP_NIGHTS`).
- **The tab an answer re-renders** comes from a `tabidachi-tab` header
  the itinerary sends (`hx-headers`), else the page's address, else
  Route for a trip without stops.
- **A tripwire-stopped `add_stop`** keeps its place in the list as a
  nameless stand-in, so the agent's `n2` still means its second add.
- **Settings home search** is a plain form (a page load), not HTMX.

Not verified here: the route map image (maps and place search need https
services the sandbox check does not reach); new stops' place and time
zone lookups against real Nominatim; a real model or Hermes agent on a
route ask.

## Milestone 4 (built 2026-12-14)

All eight steps of the plan below are built; where the code differs from
the plan, the differences are listed here and the plan is kept as written.

What exists:

- **Core**: `traveler` (interests, pace, budget, mobility, food) and
  `agent`: `handles` (`s1`, `d5`, `d5i3`, `i4`), `context` (the text per
  focus and profile: excluded values become placeholders such as
  `[booking ref 1]`, then a caseless pass catches them anywhere else),
  `tripwire` (normalized and percent-decoded, values under four
  characters unchecked), `proposal` (strict serde for ideas, changes and
  the question; changes resolved to ops one by one), `prompt` (the
  desk's rules, the Hermes answer format, the tool schemas).
- **Store** (`0004_agents.sql`): `agents` (key sealed, AAD id +
  `/agent-key`, one default per person, twenty at most),
  `traveler_profiles`, `agent_runs` (one running per trip; transcript
  sealed, AAD id + `/run`), `ideas`, `proposals`,
  `imports.options_done`.
- **Server** (`desk/`): the streaming OpenAI-compatible client (tool
  calls assembled from deltas, a plain JSON answer accepted too; 300 s to
  the first byte, 60 s between), the Hermes client (capabilities, a
  session per ask, run, events, approvals declined, stop), an SSE line
  parser, the tools (Overpass, Wikivoyage, SearXNG, `read_page` with its
  address checks; a day's cache), runs (start, question and answer, Stop,
  orphans failed at start), ideas and proposals.
- **Pages**: Settings gains "You as a traveler" and Agents (add, edit,
  Check connection with the model list, what it may see, remove). The
  Ask sheet from the trip head, a stop, a day or a plan (presets, the
  agent's facts and warning, earlier asks; the run streams in while it
  works, then the panel and itinerary refresh). "What it was sent" per
  run. The stop's ideas board (Put on a day or drag it there, Keep for
  later, Dismiss with Undo), proposals above the itinerary (Accept all,
  Dismiss, what could not be used) and their changes as dashed ghost
  items in their days (Accept each). "Move to private" after saving
  notes; "Turn v1 options into ideas" on imported trips.
- **Tests**: 51 core unit tests (the agent ones: no UUID and no excluded
  value in over 200 contexts across profiles and focuses, the tripwire,
  partial changes, the Hermes block), 39 server unit tests, and
  `desk_pg` (2) against stand-ins for an OpenAI-compatible model with
  scripted tool calls, a Hermes agent and Overpass: what was sent, the
  sealed key, the tripwire, ideas with their place, ghost changes
  accepted as the agent, Put on, Dismiss and Undo, a question answered,
  one run per trip, Stop, a Hermes run with its approval declined, other
  people refused; the note offer and v1 options. Besides the earlier
  suites; `ui_rules` (8).
- **Checked in headless Chromium** (2026-12-14) against a scripted
  stand-in model: profile, agent with Check connection, an ask on a stop
  streaming in, What it was sent, the board and ghosts at 390 and 1440
  px in both themes, accepting, placing, dismissing and Undo, v1
  options, the note offer, print without the desk: nothing wider than
  the viewport, no console errors, no CSP violations. Cover search was
  on for this run; place search and Wikivoyage off. `cargo deny` was
  not run in the sandbox.

Differences from the plan (2026-12-14, with the reason):

1. **A Hermes agent kind** (the owner's addition): see "Agents" in the
   plan. It sees no class by default, even when local, because its own
   tools can reach the web whatever Tabidachi offers.
2. **Idea photos only for sights, activities and day trips**: a meal's or
   shop's name rarely finds the right picture.
3. **Per-change Accept keeps a proposal pending** until every change is
   accepted or it is dismissed; then it is accepted, partly accepted or
   dismissed. A change that no longer applies shows why and has no Accept.
4. **Tools are on by default** against the public Overpass and
   Wikivoyage (each can be pointed elsewhere or turned off); SearXNG is
   off unless set. reqwest needed no `stream` feature (`chunk()`);
   `futures-util`, already in the lock file, became a direct dependency
   for the SSE body.
5. **A stop without a place** (every v1 import) is anchored for
   `places_near` at the median of its days' plans with places, journeys
   left out, instead of failing.
6. **A value moved from a day's notes goes on its stop**, where its
   chips show; trip-level values have no place on the page. The way
   home's notes get no offer.
7. **v1 options become `day_trip` cards when the title says so**,
   `activity` otherwise, from "your v1 options"; offered once per file
   (`imports.options_done`), Turn or No thanks.
8. **Put on has no Undo of its own**: the new plan is removed from its
   sheet like any other (which has Undo); the card stays placed.
9. **The desk is the editor's only**: share links and paper never load
   ideas or proposals (`trip::load_plain`), and print hides them.
10. **Stored ops round-trip** (found here): `ItemPatch` and the other
    patch fields now skip unset values when written, so a stored
    proposal no longer clears a plan's start when read back.

## Design system (built in milestone 1)

Tabidachi's own, built the way CDRack's is (semantic classes, tokens,
cascade layers `tokens < base < layout < components < pages`, themes
that only redefine roles, system fonts, inline SVG icons, nothing
external). Rules a test enforces are listed under Milestone 1.

- **Brand**: ai-iro indigo (`--brand`) for primary actions and the
  current page; **sunrise** amber (`--sunrise`) for the logo's sun,
  highlights, and proposals from an agent (dashed sunrise outlines).
  Dark is a slightly blue night sky; light is its daytime pair; the
  default follows the device.
- **The horizon** (`.horizon`) is the signature: a sky in the accent, the
  sun on the horizon line, water below. Its sun rises once when a page
  opens (`--sun-drop`, a registered property; reduced motion skips it).
  `--horizon-at` moves the line; the Trips hero puts it on the bottom
  edge so text never sits on the water. Covers will layer a photo on top.
- **Accents**: `data-accent="#rrggbb"` on any element; `app.js` sets
  `--accent-source` through the CSSOM (the CSP forbids inline styles),
  and `--accent-wash`, `--accent-tint` and `--accent-ink` are declared on
  `:root, [data-accent]`, because a custom property's `var()` resolves
  where it is declared: derivatives only on `:root` would ignore a card's
  own accent (found while building).
- **Itinerary pieces, ready for milestone 2** (shown on `/design`):
  `.trip-card`, `.day` with `.day-head`, `.timeline` of `.item`s (time,
  kind icon on the accent line, body; `data-kind` for transit and stay),
  `.item-proposed` for an agent's proposal, `.gap` for travel between
  items, and `.chip` (booked), `.chip-private` (a lock, dashed) and
  `.chip-idea`.
- **Shell**: sidebar from 48rem (brand, Trips, Admin group, the account
  with avatar and sign out), a bottom tab bar below; `#main` scrolls on
  its own.

## Milestone 6 plan: polish (approved 2026-12-14, both choices as recommended)

**Goal.** Smooth what milestones 1 to 5 built before adding features. No
new tables and no new dependencies. Every finding below comes from a
walk through every page and sheet at 390 and 1440 px in both themes
(2026-12-14, the Kansai fixture plus one agent ask against the stand-in).
That walk found no overflow, console error or CSP violation; what it
found is layout, wording and flow.

**Done when:** the owner uses a real trip for a while on the phone and
the computer and the list below is closed, or each open item has a
reason here.

### Findings

Layout (the shared design system, fixed once for every page):

1. **Fields side by side do not line up** when one has a hint ("From
   optional", "Up to optional", "Children's ages optional"): the hint
   pushes its input down. Start forms, the brief, and others.
2. **A radio label that wraps drops below its radio** (Settings, Pace:
   "Slow: one or two things a day...").
3. **Forms stretch the full width on a computer** (Add an agent,
   Settings): inputs 70rem wide. A readable measure is about 40rem.
4. **An icon before a link breaks onto its own line** ("Import a trip"
   on the trips page).
5. **The day head's two icon buttons sit far apart** (Ask and Name and
   notes), because the closed `details` keeps its width.
6. **The private value's Kind select is cut off on a phone** ("Flight or
   trai").
7. **Panels stack without a gap** on the import page (the file panel and
   Earlier imports).

Pages and flow:

8. **The trips page hides your trips**: the hero, then two start forms,
   then the trips, which on a computer begin at 1,100 px and on a phone
   after two screens (choice 1).
9. **The trip head has six actions in a row**, Delete trip among them; on
   a phone they take three lines above the itinerary (choice 2).
10. **A share link is "shown this once" with no Copy button**; `app.js`
    already has `data-copy`.
11. **The transit sheet asks "Leaves" twice**: the plan's start and the
    first leg's departure, which `ops` keeps equal.
12. **The plan sheet's lone Ask button** sits centered between Private
    details and Move; it belongs in the sheet head beside Close.
13. **Idea cards say "Put on" twice** (a label, a select, then a "Put on"
    button).
14. **Ghost wording**: "Change This day named Temples, slowly" should
    read "Name this day: Temples, slowly"; the other ghost texts get the
    same read-through.
15. **The Route view says "Home not set" at the top and "Home" at the
    bottom** of the same trip.
16. **Settings, Home with place search off shows only "No home yet"**,
    with no way to set it and no reason; say that place search is off on
    this server.
17. **Settings, You as a traveler**: 22 interests as one long column of
    checkboxes on a phone; as wrapping chips (checkboxes styled as
    toggles) they fit in a screen.
18. **People: your own row offers "Make traveler"**, and with no name
    shows the email twice.
19. **Two agents may share a name**, so the Ask sheet's choice is
    ambiguous; refuse a duplicate name.
20. **The not-found page** is a callout in an empty card with no heading;
    give it a title and the same way back.

Wording read-through: every page once more for "plan" against "item",
sentence case, and American English, as the design system says.

### Steps

1. The design system fixes (1 to 7), checked on `/design` first.
2. Trips page and trip head (8, 9, choices 1 and 2).
3. Sheets and cards (10 to 14).
4. Route, Settings, People, agents, not found (15 to 20).
5. The wording read-through.
6. The same browser walk again at both widths and themes; `ui_rules`,
   the test suites, docs.

Version: `2.1.0-dev` continues; the polish ships in 2.1.0 with
milestone 5.

### Not in milestone 6

New features of any size: confirmations and MCP (milestone 7), the today
view and offline share (milestone 8), interactive maps, drag for stops.

### Choices for the owner (answered 2026-12-14: both as recommended)

1. **The trips page once you have trips**: your trips first, under a
   short head with a "New trip" button that opens both start forms (the
   trip you know, or plan it with an agent) in a sheet (recommended); the
   empty state stays as it is now. Or keep the forms on the page but
   folded into one panel with two tabs, above the trips.
2. **The trip head**: Ask, Share and Title and dates stay; Download,
   Print and Delete trip move into a "More" menu (recommended; Delete is
   no longer one tap from Share). Or keep all six, smaller, on one line.

## Milestone 7 plan: bounds, wishlist, draft (drafted 2026-12-15 from the owner's idea; approved 2026-12-15, every choice as recommended)

**Why.** The owner, planning British Columbia with only a two-day family
stay fixed: today an idea needs a stop first, "Put on" defaults to day 1,
and nothing shows where ideas sit relative to each other, so a first
itinerary means adding everything to day 1 and asking the agent to split
it. The owner's order: first the **bounds** a traveler usually knows,
then a **wishlist** of things to do within them, picked yes or no, and
only then a **draft** route with days, built from the picks. This keeps
the contract (the agent proposes, you place; phases are views): the
draft is one proposal of ghost stops and plans, accepted all or in part.

**Done when:** the owner starts a BC trip from bounds only (fly into
Vancouver on a date, out of Calgary on a date, two nights with family in
Kelowna on fixed dates, two must-sees), asks for ideas across the
region, sees them on a map with photos and links, marks about fifteen as
wanted, asks for a draft, and accepts a route with days in which the
family nights and the start and end are where they were set, and every
wanted idea is on a day or named as left out with a reason.

Version: building starts by setting the workspace to `2.2.0-dev`.

### Bounds (the brief grows)

- **Starts**: a place and a date; **Ends**: a place and a date (open jaw
  allowed). Home, when set, fills both; a date pair sets the trip dates.
- **Fixed days** (choice 2): a date or date range, a place and what
  ("Family", "Park tickets"); overnight or a day plan. They are held:
  the draft must keep them, and on accept they become a stop with a held
  stay or a plan marked booked, so later proposals cannot move them.
- **Must-sees** stay as they are and are always on the wishlist.
- The "Plan it with an agent" start form asks for these (choice 6); the
  "first stop" form stays for trips already known.

### Wishlist (ideas before stops)

- Ideas may belong to the **trip** instead of a stop. A trip without
  stops opens on a **Wishlist** view (tabs: Wishlist, Route, Days).
- Each card: photo, kind, place, typical time, why, **official link**,
  and **tickets** (choice 4): required, advised, not needed or unknown,
  with a short note ("timed entry, books out weeks ahead").
- Actions: **Want** / **Not for us** (and Undo). No day picking here.
- A **map** of the cards (choice 3), numbered pins matching the list,
  with the start, end and fixed days drawn; without tiles, the list
  groups by area.
- Asks: "Ideas along the way", "More like the ones I want", "Day trips
  from the fixed days' place". The context sends the bounds and the
  wanted and refused ideas, so it does not repeat itself.
- **Photos**: the existing cover pipeline (Wikimedia without keys,
  Pexels/Unsplash with), searched as "title, area" instead of the title
  alone; no photo is fine. **Links**: https only, shown with their
  domain, `rel="noopener noreferrer"`; the server never fetches them
  (no new trust surface), and agents without web access are told to
  leave the link out rather than guess.

### Draft

- "Build a draft" (enabled once something is wanted) sends the bounds,
  fixed days and wanted ideas with their coordinates, plus server-made
  **areas**: the wanted ideas grouped by distance (a simple clustering),
  with the distances between areas, so a small local model starts from
  geography instead of guessing it.
- The agent answers with one proposal: route operations (stops and
  nights) and a new `place_idea {idea, day}` operation, plus a
  `left_out {idea, reason}` list. Core refuses a draft that moves a
  fixed day, the start or the end, overfills a day (more than about
  nine hours of typical time) or drops a wanted idea without a reason.
- It shows as ghosts on Route and Days; Accept all goes through the
  ordinary applier as `agent:<name>`. A trip that already has stops may
  ask for a draft too; then it may only add.

### Also

- **"Put on" no longer defaults to day 1** (choice 5): the day of that
  stop with the least planned time, and with a place, the day whose
  plans are nearest.

### Tables (`0007_wishlist.sql`)

- `trips`: `start_place`, `end_place` (places), dates as now.
- `trip_fixed (id, trip, first_day, nights, place, title, kind)`;
  journaled through `SetTrip`-style operations.
- `ideas`: `stop` nullable, `url text`, `tickets text CHECK (...)`,
  `tickets_note text`; status `new | kept | placed | dismissed` keeps its
  values ("Want" is `kept` on screen).

### Steps

1. Migration, core types (bounds, fixed days, trip ideas, tickets,
   `place_idea`, `left_out`), validation tests.
2. Brief sheet and start form with bounds and fixed days.
3. Wishlist view, map, Want / Not for us, photo query, link and tickets
   on cards; "Put on" default.
4. Context, asks and presets for the wishlist; areas clustering.
5. Draft proposal: operations, refusal rules, ghosts, accept.
6. Stand-in and Hermes formats, tests, browser walk, AGENTS.md and
   CHANGELOG.

### Not in milestone 7

- A to-book checklist and booking reminders (with confirmations, now
  milestone 8). Opening hours and prices checked live. Travel times by
  road or ferry (straight-line distances stay; the agent names the way).

### Choices for the owner (answered 2026-12-15: all as recommended)

1. **Order.** Recommended: this becomes milestone 7; confirmations and
   MCP move to 8 (plan kept), travel to 9.
2. **Fixed days.** Recommended: kept as bounds until the draft is
   accepted, then a held stay or booked plan. Alternative: they become
   stops right away.
3. **Wishlist map.** Recommended: map plus numbered list. Alternative:
   list grouped by area only.
4. **Tickets.** Recommended: the field on cards now, filled by the
   agent; the checklist later. Alternative: all of it later.
5. **"Put on" default.** Recommended: least-full or nearest day, in
   this milestone. Alternative: a separate quick fix first.
6. **Start form.** Recommended: "Plan it with an agent" asks for the
   bounds; the first-stop form stays. Alternative: one form for both.

## Milestone 7 additions plan: who is going, Maybe (drafted 2026-12-15 from the owner's feedback; approved 2026-12-15, every choice as recommended; built the same day, see "Milestone 7 additions (built)")

**Why.** The owner, on the built wishlist: (1) say who travels, "2
adults and 2 children", ages optional; (2) "Not for us" is wrong for an
idea they like but have enough of ("eight same-ish hikes, I chose the
coolest one"); they want to keep those, come back to them and maybe
swap, while still getting several options to choose from.

What exists: the brief has adults and children's ages (Route, The
brief), and the agent sees "Who: ...". There is no count without ages,
and neither the start form nor the Wishlist panel asks. "Not for us"
puts the idea under "turned down" and the agent is told not to offer it
again; nothing about its sort. Wanted ideas feed "More like the ones I
want".

### Who is going

- The brief gains a children count: "Children" (a number) and "Ages"
  (optional, fewer ages than children is fine). "Who: 2 adults and 2
  children (7 and 11)", or "... 2 children" without ages.
- Asked on the start form and shown in "What you know already" as a
  **Who** row with its own small editor.

### Maybe

- A third button on wishlist cards, **Maybe** (choice 2), between Want
  and Not for us. Status `maybe`; the card moves to a folded **Maybe
  (n)** shelf under the list, with Want and Not for us there at any time.
- The agent is told the difference: turned down means "not this, nor
  close copies"; Maybe means "liked, but enough of this sort for now: do
  not repeat these and do not add more of the same sort".
- **Groups** (choice 3): ideas carry a short `group` from the agent
  ("Hikes near Banff"); without one, the server groups by kind and area.
  The wishlist shows a group's cards together. After Want on one card in
  a group with others undecided, the notice offers "Put the other 7
  hikes on Maybe" (one click, Undo). Nothing moves without that click.
- **Second chances:** the draft context lists Maybe ideas as backups; the
  agent may put one on a day with room, marked as a backup in the
  proposal. On Days, a day under about five hours of plans shows "Maybe
  nearby: X" for a Maybe within 30 km, with Put on.

### Choices (answered 2026-12-15: all as recommended)

1. **Who: a party in the brief** (recommended), or named companions
   (people with names, food and mobility each). Named companions belong
   with accounts and sharing, later.
2. **Name of the button.** Recommended **Maybe** (short, says
   "reconsider"); alternatives "Later" (reads like a time in the trip),
   "Set aside", "Save for later" (long on a phone).
3. **How smart.** (a) the shelf only; (b) shelf + groups + the one-click
   "Put the others on Maybe" (recommended); (c) (b) but moving the others
   automatically on Want (surprising, easy to lose a favorite); (d) (b)
   plus the backups in drafts and "Maybe nearby" on Days (recommended
   together with (b); it is the "reconsider" moment).

Tables: `ideas.group text default ''`, status check gains `maybe`
(`0008_maybe.sql`); `brief.children_count` in the JSON. Ships in 2.2.0.

## Trip layout plan: the agent column, centered or full (drafted 2026-12-16 from the owner's feedback; approved 2026-12-16, every choice as recommended, plus Preview (item 6); built the same day, see "Trip layout (built)")

**Why.** The owner: keep the agent at hand in a third column on the
right instead of a popover, closable to a small toolbar for those who
want the itinerary wide; and let the itinerary be narrower, days one
under another instead of the grid, which feels busy. Both optional; the
owner will mostly keep the column open.

What exists: the trip page is the side nav plus one column (at most
76rem). The ask panel shares `#sheet` with the plan, stay, cover, share
and brief editors: a fixed overlay on the right from 48rem, a bottom
sheet on a phone. Days sit in an auto-fill grid (25rem columns), so on a
wide screen they flow side by side. The theme is saved on the account
("Look" in Settings).

The plan:

1. **The agent column.** On a trip, from 72rem wide, the page gets a
   third column on the right (about 24rem): the ask panel lives there,
   always, with the panel for the tab you are on (Wishlist, Route, the
   whole trip on Days). Ask on a stop, a day or a plan fills it with that
   one; a running ask streams there, and its progress stays in view while
   you edit. It scrolls on its own.
2. **Folded to a rail.** Its close button folds it into a slim rail
   (about 3rem) with an Ask button that opens it again, and a dot when an
   ask is working or waiting for your answer. Folded, the itinerary takes
   the room.
3. **No popover for the agent where the column fits.** One host element
   holds the ask panel; CSS places it: in the column on a wide screen, as
   today's overlay between 48rem and 72rem, a bottom sheet on a phone.
   The editors (plan, stay, cover, share, brief) stay overlays in all
   cases.
4. **Centered or full.** A second switch, open or folded alike:
   **Centered** puts the itinerary in one readable column (about 46rem),
   days one under another; **Full** is today's width and day grid. A
   small toggle in the trip's view tabs, and both switches in Settings,
   Look.
5. **Remembered.** Both are saved on the account like the theme (a new
   migration), so every computer opens the same way and the page renders
   right on the first paint, no flash. Phones ignore both: one column
   there already.
6. **Preview** (the owner's addition on approval): a Preview button on
   the trip head opens the trip as it stands, with no tools, ideas,
   proposals or Maybe suggestions: the share view's markup for the
   owner, with a slim bar (Back to the trip, Print).

Choices for the owner:

1. **The column folds to a rail, with no popover for the agent where it
   fits** (recommended: your second idea; one place to look) or a docked
   panel with a pop-out button to today's overlay.
2. **Defaults: column open, Centered** (recommended: what you will use;
   others fold or widen once and it stays) or column open, Full.
3. **Saved on the account** (recommended: same on every computer, right
   on first paint) or per browser.
4. **Editors stay overlays** (recommended: short visits, and the agent's
   progress stays visible beside them) or they open in the column too,
   taking the agent's place for the moment.

Done when: at 1440 px the agent column with a run streaming and the
itinerary centered; folded to the rail with the working dot; Full with
the column open and folded; at 1024 px and 390 px the overlay and bottom
sheet as today; both switches remembered after a reload; `ui_rules` and
`desk_pg` green; nothing wider than the viewport, no console errors.

## Stuck asks plan: see them, stop them, ask again (drafted 2026-12-15 from the owner's feedback; approved 2026-12-15, every choice as recommended; built 2026-12-16, see "Stuck asks (built)")

**Why.** The owner, on a draft ask: it fails at once because an earlier
request is still pending, that request never finishes, and the only way
out is deleting its chat in Hermes by hand. They want to stop a dead
ask and send a new one, or at least see what is going on. **No new
timeouts**: a local agent gets all the time it needs; nothing queues.

What exists (read from the code and Hermes's source, 2026-12-15):

- One ask runs per trip. A second ask gets the bare line "An agent is
  already working on this trip; wait for it or stop it." The running
  ask, and its Stop, show only in the panel it was asked from, so a
  stuck Wishlist ask cannot be found from the Draft button.
- Hermes sends a keepalive every 10 s, so Tabidachi waits forever on a
  run that is alive but stuck. That is right, but the panel cannot tell
  "thinking" from "stuck".
- Hermes's run id lives only in memory. When an ask ends any way but
  Stop (Tabidachi lost the stream, the answer did not read, the server
  restarted), Hermes is never told and its run goes on. Hermes caps
  runs at once (`gateway.api_server.max_concurrent_runs`) and answers
  429 past it, so the forgotten run refuses every later ask until it is
  deleted in Hermes.
- Hermes offers what is needed: `GET /v1/runs/{id}` (status `queued`,
  `running`, `waiting_for_approval`, `stopping`, `completed`, `failed`,
  `cancelled`, `interrupted`; 404 when it no longer knows the run),
  `POST /v1/runs/{id}/stop` (a hard interrupt, no force), and events
  that replay from `Last-Event-ID`. It has no list of runs, so
  Tabidachi can only see the runs it started itself.

The plan:

1. **Hermes always hears the end.** The Hermes run id is stored on the
   ask (migration `0009_remote_run.sql`). Every early end sends Hermes
   Stop: Stop, an error, an answer that does not read, and asks a
   restart left behind (settled as today, then stopped in Hermes).
2. **Progress you can read, no deadline.** A running ask shows how long
   it has worked and its last progress: "Working 1 h 12 min · last
   progress 40 min ago: Hermes used web_search". Keepalives prove
   Hermes is reachable, not that it moves. While no event comes,
   Tabidachi asks Hermes for the run's status once a minute and shows
   it ("Hermes: waiting for approval", "queued", "stopping"). When
   Hermes says the run ended, or no longer knows it (it restarted), the
   ask ends with that, instead of waiting on a stream that will never
   finish. That is the stuck state Hermes will not recover from, read
   from Hermes, not guessed from a clock.
3. **The refusal shows the ask in the way.** Instead of the bare line,
   the panel shows the running ask (what was asked, from which panel,
   how long, last progress) with **Stop it** and **Stop it and send
   mine** (stops it, then sends the new words; nothing queues).
4. **Hermes says it is full.** On a 429 the panel says Hermes is at its
   limit of runs at once and lists Tabidachi's own asks Hermes still
   runs (their status read from Hermes), each with Stop. Runs started
   elsewhere cannot be seen; the panel says so.
5. **Stop is honest.** After Stop, the ask shows Hermes's status of its
   run. When Hermes still says `stopping` or `running`, the panel says
   Hermes has not let go yet (it may be inside a model call), with
   "Check again"; restarting Hermes ends it. No force exists in Hermes.

Choices for the owner:

1. **After a Tabidachi restart, pick up the Hermes run again**
   (recommended: the ask follows the same run again from Hermes's
   replay, so a restart throws away no work) or stop it in Hermes.
2. **When the stream drops but Hermes still runs the job, reconnect**
   (recommended, with the same replay) or end the ask and stop it.
3. **"Stop it and send mine" on the refusal** (recommended) or Stop only.

Model endpoints (OpenAI compatible) gain 2 and 3 as well; their Stop
already closes the connection, which is their stop.

Done when: a stand-in Hermes that hangs forever, forgets a run, and
refuses with 429 gives, in `desk_pg`: the progress line and Hermes's
status, the refusal with the ask in the way, "Stop it and send mine"
starting the new ask, Hermes told to stop on every early end and after
a restart, and the 429 list; checked in headless Chromium.

## Calm trip view plan: suggestions beside the trip, nothing jumps (drafted 2026-12-16 from the owner's feedback; approved 2026-12-16, every choice as recommended; built the same day, see "Calm trip view (built)")

The owner: the "Ideas for" boards and other agent suggestions are easy to
spot but clutter the trip, and confirming or dismissing them shifts the
whole page; the head's More opens in place, stretching the head. Goal: the
trip shows the trip; what an agent suggests waits beside it; a decision
changes only the thing decided.

Where the shifts come from today: every idea, proposal and Wishlist
decision re-renders all of `#itinerary`, so the card vanishes, the grid
reflows and the browser loses its scroll anchor. More and Title and dates
are `<details>` inside the hero, which grows when they open.

1. **Ideas for a stop move to the agent column.** The board leaves the
   Days view; the stop's header gets a small chip, "4 ideas". It opens the
   column (the overlay below 72rem) on a new panel, "Ideas for Kyoto", with
   compact cards (photo thumbnail, title, kind, time, tickets, why) and the
   same Put on (day picker), Keep for later and Dismiss. On a wide screen a
   card still drags from the column onto a day. Put on adds the plan to its
   day (the one change you asked for) and updates the chip; Keep and
   Dismiss touch only the column.
2. **Proposals wait in the column.** The "Hermes proposes 6 changes" banner
   with Accept all and Dismiss moves to the top of the column's resting
   panel, as "Waiting for you". The dashed changes stay in their days and
   on Route, where they are the change itself; Accept turns one solid in
   place. When the column is folded the rail shows a count; on a phone a
   small floating "6 proposed changes" button opens it. It floats, so it
   moves nothing.
3. **A decision changes only its card.** Idea, proposal and Wishlist
   buttons swap their own card (plus small out-of-band updates: the chip,
   the counts, a day that gained a plan), never the whole itinerary. A
   decided card folds to a one-line stub ("Not for us · Undo", "Wanted ·
   Undo") with a short collapse instead of a jump; the lists re-sort the
   next time the tab opens. Undo uses the existing restore.
4. **More becomes a popover.** The menu (Download, Print, Delete trip)
   opens in the top layer under its button: the browser's `popover`
   (Escape and a click outside close it, no script), placed with CSS
   anchor positioning where the browser has it and a few lines of app.js
   where it does not. Title and dates opens in the editor sheet, like
   every other editor. The head never changes size.

No new library: no morphing (idiomorph) and no animation package; the
collapse is CSS.

### Choices for the owner

1. **Where a stop's ideas go.** (a, recommended) The agent column, with a
   count chip on the stop. (b) They stay in the stop, closed behind "4 ideas
   for Kyoto" until opened. (c) One row in the stop that scrolls sideways.
   (b) and (c) still put suggestions in the trip; (a) keeps the trip clean
   and the column is already where the agent lives.
2. **Where a proposal's summary goes.** (a, recommended) The column, with
   the rail count and the phone button. (b) A thin bar stuck to the top of
   the trip while a proposal is open.
3. **Decided cards.** (a, recommended) A one-line stub with Undo until the
   tab opens again. (b) They disappear at once, with the collapse, no Undo.
4. **Title and dates.** (a, recommended) The editor sheet. (b) A popover
   like More.

## Photos plan: a picture on every banner and on the plans that deserve one (drafted 2026-12-16 from the owner's feedback; approved 2026-12-17, every choice as recommended)

The owner: photos are a big part of the visual itinerary, yet few trips
show any. Headers (stop banners) first, then activities. Upload, search
and pick, or let the agent find them; no extra buttons, folded into the
edits that already exist.

What the investigation found:

- **Imports never look photos up.** `auto_cover` runs for stops added by
  hand or by an accepted route proposal, not for imported stops; a 1.x
  file only references its photos (`/uploads/...`), so imported trips have
  none at all.
- **Plans cannot hold a photo**: `items` has no image column. Agent ideas
  do get photos (`desk::ideas::photo`), and placing one drops it.
- **Finding is blind and one at a time**: a stop's name goes to the
  Wikipedia lead photo, Pexels and a Commons search, and the sheet shows
  one result ("Another one"), never a choice.
- **Places forget their Wikidata link**: Nominatim can return the
  OpenStreetMap `wikidata` tag (`extratags=1`), the most precise way to a
  venue's own photo (Wikidata's image, P18). We do not ask for it.
- **The maps the owner saw are the stop maps** under a banner; a banner
  with no cover shows its color. On the owner's server the background
  lookups found nothing for new stops either; the log says why
  (`docker logs tabidachi-app 2>&1 | grep -iE "wikipedia|wikimedia|cover"`).
  That comes first: if lookups fail there, nothing below shows.

The plan:

1. **One photo picker for stops and plans.** The cover sheet becomes a
   picker: the search shows six candidates at once (thumbnails fetched by
   the server from the allowed image hosts only, kept in memory for ten
   minutes under random ids, never a URL from the browser), pick one, or
   upload, or remove. "More" fetches the next six. Same sheet for a plan.
2. **Plans get a photo** (migration: `items.image`, like `ideas.image`).
   It lives in the plan's edit sheet as a "Photo" section (no new button
   on the card). Placing an idea carries its photo over. Transit and note
   plans have none.
3. **Shown where it reads well**: on the day, a plan with a photo shows a
   small square thumbnail at the card's end; Preview, print and share
   links show it wider beside the plan. No photo, no space taken.
4. **Precise sources first.** Places keep `wikidata` from the search
   (migration: `places.wikidata`); a place's own photo comes from
   Wikidata, then its Wikipedia article. Library searches (Commons,
   Pexels) only for stops and for the picker, where a person chooses.
5. **Automatic, in the background, rate-limited**: a new stop as now; an
   imported trip's stops after the import is confirmed; a plan when it
   gets a place with a Wikidata link or comes from an idea. One queue per
   server, one lookup a second, retried after a 429, so a 20-stop import
   does not trip Wikimedia's limits. Restart loses the queue; nothing is
   half-written.
6. **The agent finds photos**: a new change kind, `set_photo`, for a stop
   or a plan, with a search phrase the agent chooses ("Fushimi Inari
   Taisha torii", not "Explore the shrine"). The server resolves it to a
   real photo from the allowed hosts before the traveler sees it; the
   agent never supplies an image URL. A preset ask, "Find photos for this
   trip", covers every stop and plan without one.
7. **Credits everywhere a photo shows**, as covers do now. Unsplash stays
   out (hotlinking, decided in milestone 2).

Choices for the owner:

1. **What the agent's photos do.** (a) A photo for something that has
   none is set straight away (each with Undo in its sheet); replacing a
   photo you already have is a proposal to accept. (b) Every photo is a
   proposal, shown dashed. (c) No agent photos; the server's own lookups
   only. *Recommended: (a).* The agent still never touches the itinerary;
   a photo is presentation, and the owner asked for it to be automatic.
2. **Plan photos on the day.** (a) A small thumbnail at the card's end,
   bigger in Preview, print and share. (b) Only in Preview, print and
   share; the working view stays text. *Recommended: (a).*
3. **Automatic photos for plans.** (a) Only from precise sources (the
   place's Wikidata or Wikipedia photo, an idea's photo); never a library
   search on a plan's title. (b) Also a library search by title.
   *Recommended: (a)*: "Explore Namba area" would find someone's random
   street photo; a wrong photo is worse than none.
4. **Picking a cover.** (a) Six candidates to choose from, as above.
   (b) Keep one at a time. *Recommended: (a)*, which replaces milestone
   2's "one at a time" decision at the owner's request.

Done when: a 1.x import shows covers on every stop within a minute or
two; putting an agent idea on a day keeps its photo; a plan's sheet can
search, pick, upload and remove; "Find photos for this trip" fills the
gaps through a Hermes agent; nothing loads from another origin (CSP
unchanged); the owner's server shows the photos.

Version: building starts by setting the workspace to `0.2.0-dev`.

## Photos (built)

Built 2026-12-17 as planned, with every choice as recommended; shipped as
0.2.0. What it is, and where it differs from the plan:

- **One queue** (`photos.rs`): a single worker per server, one lookup a
  second, a 429 retried twice (30 s, then 60 s), a bounded backlog
  (2000; more are dropped and logged). A lookup that fills a slot
  (`Then::Fill`) is skipped when the slot has a photo by its turn and is
  set with `only_if_empty`, so it never replaces a photo someone chose
  meanwhile. The same fill lookup is not repeated for a day (in memory),
  which lets every change queue a trip's gaps without asking the photo
  sites again. A picture that could not be set is deleted.
- **What is queued**: `fill_gaps` after an import is confirmed (both
  formats), after any accepted proposal, and after a web edit that adds or
  changes a plan or stop; plus a new stop's own lookup as before (by its
  name; `fill_gaps` searches by its place's name). Idea photos go through
  the same queue.
- **Plan photos come from precise sources only** (choice 3): the place's
  Wikidata image (P18), else the Wikipedia lead photo of the article
  titled exactly like the place, else, for an activity without a place,
  titled like the plan. Disambiguation pages are skipped. A meal without a
  place is never looked up ("Lunch" has an article). No library search on
  a plan's title, ever. Placing an idea (from the board or by an accepted
  draft) copies its photo to the plan when the plan has none.
- **Places keep their Wikidata id**: Nominatim is asked with
  `extratags=1`; `places.wikidata` (migration 0011) is stored when a place
  is chosen, and a place stored earlier learns it the next time it is
  chosen.
- **Wikimedia sizes**: a banner needs a landscape photo at least 1200
  wide; a plan photo at least 480 on its short side. Commons is asked for
  a 1920 wide copy, the picker shows 330 wide ones re-encoded to 400 px.
- **The picker** is one sheet for stops (`/stops/{sid}/cover`, paths
  kept) and plans (`/items/{iid}/photo`): six candidates, "More photos"
  for the next six, upload, remove. Candidates live in memory under random
  tokens for ten minutes (at most 600), belong to the person who searched,
  and their small copies are fetched from the allowed image hosts and
  encoded again here before the browser sees them. Picking downloads the
  full size and stores it like an upload's. A plan's sheet shows its photo
  with "Add a photo" or "Change the photo"; journeys and notes have none.
  This replaces milestone 2's "one at a time" cover search.
- **Shown**: a 3.5rem square at a plan card's end in the editor; 6rem
  (9rem from 48rem wide) in Preview, print and share links. Share links
  serve plan photos too. No credit on the page (see "Photo viewer").
- **The agent asks, the server finds** (choice 1). Differs from the plan:
  not a `set_photo` change kind, because a photo for an empty slot is set
  straight away and is not an itinerary change. Agents get a
  `propose_photos` tool (Hermes: a `photos` list in its block) taking a
  handle and a few words; the words pass the tripwire, and the server
  searches every source with them. An agent never gives a picture's
  address. Stops and activity or meal plans without a photo are marked
  "(no photo)" in the context when photos are on. Something without a
  photo gets the find (Undo is the sheet's Remove); something with one
  gets an offer in `photo_picks` (not `proposals`: no ops, no partial
  accepts), shown in "Waiting for you" with "Use it" and "Keep mine" and
  counted like a proposed change. The preset "Find photos for the stops and
  plans without one" is shown only when the server looks photos up.
- **Collected pictures**: `images::collect` now also keeps a picture a
  plan or a waiting offer uses.
- **What leaves the server**: as before, place and stop names and the
  agent's words go to Wikipedia, Wikimedia Commons and Pexels (when a key
  is set); Wikidata (`wikidata.org`) is new, asked with an item id only.

## Photo viewer (decided 2026-12-17)

The owner found the credits on banners and plan photos distracting: this is
a private planner, not a public showing. Decided:

- **No credit on the page.** Banners, the trip's cover, plan photos and the
  picker show none. The credit is still stored and travels with each photo
  as `data-view-credit` and `data-view-source`.
- **Photos open in a viewer**: one native `<dialog>` per page (base.html,
  `_cover.html` `viewer()`), filled by app.js. A plan photo is a button;
  a banner or the trip's cover opens on a click on its empty parts (not on
  links, buttons or forms, not after selecting text), and a button behind
  the text makes it reachable by keyboard. The viewer steps through every
  photo on the page in order (arrows, arrow keys, swipe), showing each
  once (the trip's cover is its first stop's), with the name and "2 / 9".
  Escape, the close button or a click on the backdrop closes it.
- **The credit lives behind (i)** in the viewer, hidden by default and
  hidden again on every photo; its "Source" link only for https addresses.
  This keeps CC BY and BY-SA attribution reachable for the photos a share
  link shows to others (Pexels asks for none), at no cost to the page.
  Uploads have no credit and no (i).
- Checked on a static copy of the markup in headless Chromium (desktop
  and phone): banner click, (i), arrows, Escape, keyboard, no script
  errors. Not yet in the running app.

## Milestone 8 plan: confirmations and MCP (drafted 2026-12-14 as milestone 6, deferred by the owner the same day; renumbered 8 on 2026-12-15; choices unanswered)

**Goal.** Two ways in that finish the contract's "Bring your own agent".
First, paste or drop a booking confirmation on a trip and get its flights
and stays, with their booking references, as a proposal you review.
Second, connect an external agent (Hermes, opencode, Claude Code) to
Tabidachi over MCP. It reads a trip's context and proposes ideas and
changes the same way the desk's agents do, and it never writes.

**Done when:**
- The owner drops three real confirmations on a trip: a flight email
  (.eml), a hotel PDF and a pasted train booking. Each becomes a proposal
  with the right days, times, stays and private values. Accepting it
  marks the bookings Booked, and the values show masked in their plans.
- A confirmation sent to an agent that may not read one is refused
  before anything leaves the server.
- Claude Code or opencode, connected with an MCP agent token, lists the
  owner's chosen trips and proposes ideas for a stop. The ideas show on
  the board, and "What it was sent" shows the context it read, without
  the classes its profile excludes.
- A token for another person's trip, or a revoked token, gets nothing.

Version: building starts by setting the workspace to `2.2.0-dev`.

### Confirmations: what goes in (choice 1)

From the trip head, "Add a confirmation" opens a sheet with a text box
and a drop zone:

- **pasted text**: the email as you see it;
- **.eml**: a saved email (`mail-parser`): the plain text part, else the
  HTML part turned into text, plus any .ics or PDF attachment;
- **.ics**: a calendar invite;
- **PDF**: text pulled out by `pdf-extract`, pure Rust. It runs in a
  blocking task with a 10 s limit and a panic guard. A scanned PDF with
  no text says so and asks for the text instead.

The limits are 5 MB per file and 200,000 characters of text, the same
caps as imports. The original is never kept: the text is sealed in
`confirmations` while it is read and reviewed, then purged after 24
hours, as import files are (choice 5). What lasts is the typed fields
and private values you accept.

### Reading it (choices 2 and 3)

Tabidachi reads what it can by itself first, with no agent involved:

- **schema.org reservations**: many airlines and hotels embed
  `FlightReservation`, `LodgingReservation`, `TrainReservation` and
  `BusReservation` JSON-LD in their emails (the same markup Gmail
  reads). They give exact times, places, references and names.
- **.ics events**: a summary, a start, an end and a location become a
  plan, or a stay when the event spans nights.

For anything else, the text goes to the agent marked **Reads
confirmations** in Settings, Agents. Only one agent has the mark, and
setting it is refused unless the agent:

- is a model endpoint, since a Hermes agent brings its own tools;
- may see every class, because the text holds all of them and cannot be
  redacted before it is read.

A cloud agent can carry the mark only when its owner has given it every
class, which is a declared choice with the honest warning next to it.
The read runs with **no tools** and a strict answer schema, so there is
nothing to call and nothing to search. With no marked agent, the sheet
says what Tabidachi found by itself and how to mark an agent.

### What it proposes

A confirmation becomes an ordinary proposal from `confirmation:<agent>`
(or `confirmation` when Tabidachi read it alone). It shows above the
itinerary with its changes as ghosts, accepted all at once or one by one
as in milestone 4. New changes in `agent::proposal`:

- `add_journey {day, title, legs, booking, private}`: a transit plan
  with legs, carrier, times and places, and `booking {status, provider}`;
- `set_stay {stop, name, place, check_in, check_out, booking, private}`;
- `book_plan {plan, booking, private}`: an existing plan gets its
  booking, such as a museum ticket that was already on a day;
- `private` is a list of `{class, label, value}` values for that plan or
  stay.

Rules, checked when the proposal is made:

- **Every private value must appear in the confirmation text** (compared
  normalized, as the tripwire compares). Anything an agent made up is
  dropped, with the reason under "could not be used".
- Dates place a plan on the day with that date. A trip without dates
  gets a `set_start` change first ("Start the trip on 3 April").
  Accepting the flight's change without it is refused, the same way as
  a new stop in milestone 5.
- A stay goes on the stop whose nights cover its dates. When none does,
  it becomes an `add_stop` with the stay (the milestone 5 machinery).
- A plan or stay that is already Booked is not overwritten. The change
  says what differs ("Your plan says 11:55, the confirmation 12:05") and
  shows as an edit you can accept.
- Proposals hold private values, so a confirmation proposal's changes
  are stored sealed (AAD: id + `/proposal`), never as plain JSON. They
  are shown masked like every private value, and share links and the API
  never see them.

The read itself is recorded like a run: what was sent, kept sealed, with
the value counts and never the values on the page.

### The MCP server (choice 4)

`/mcp` speaks the Model Context Protocol over **Streamable HTTP**,
stateless: one JSON-RPC request per POST, answered as JSON, with no
sessions and no server-sent stream. It supports the current protocol
revision and the one before it. Methods: `initialize`, `ping`,
`tools/list` and `tools/call`. Everything else gets "method not found".

**MCP agents** are a third agent kind in Settings, Agents, beside model
endpoints and Hermes. Adding one shows its token (`tba_`) once, stored
as SHA-256 like API tokens, and a ready-to-paste config for Claude Code,
opencode and Hermes. The declared facts stay the same: where it runs,
web (always on, because its own tools are not ours to see), and the
classes it may see (none by default, as for Hermes). Its trips (choice
6) are picked per agent, "All my trips" included.

The tools are the desk's, reshaped for an agent that brings its own loop:

- `list_trips`: title, dates and stop count for its trips;
- `trip_context {trip, focus}`: the same text the desk builds for that
  focus and profile, with placeholders for excluded values and handles
  (`s1`, `d5i3`), never ids;
- `places_near`, `guide`: Tabidachi's own, under the tripwire;
- `propose_ideas {trip, stop, ideas}` and
  `propose_changes {trip, summary, changes}`: the milestone 4 and 5
  formats, plan and route changes, validated the same way.

There is no `ask_choice`, because the agent asks its person directly.
Confirmation changes are not offered over MCP: an MCP agent cannot be
marked to read confirmations.

Each tool call is logged on an MCP run per trip and day ("Claude Code
over MCP"). "What it was sent" shows every `trip_context` answer, and
the proposals it made show on the trip as any agent's do, the next time
the page loads. Limits: 120 calls a minute per token, and 20 MCP agents
per person under the existing agent cap. Revoking the token or removing
the agent ends access at the next call.

### Tables (`0007_confirmations.sql`)

- `agents`: kind gains `mcp`; `token_hash` (MCP only, unique);
  `reads_confirmations` (at most one per owner); `all_trips`.
- `agent_trips (agent, trip)`.
- `confirmations`: id, trip, user, source (`paste`, `eml`, `ics`,
  `pdf`), the text sealed (AAD: id + `/confirmation`), status, run,
  expires.
- `proposals.sealed`: the changes sealed for confirmation proposals,
  with `changes` empty.
- `agent_runs.focus_kind` gains `confirmation`, and `via` (`desk`,
  `mcp`).

### Steps

1. Core: the confirmation readers (schema.org JSON-LD, .ics), the new
   changes with private values, the "value must appear in the text"
   rule, the trip-start dependency, and stay-to-stop matching. Tests
   with fixture emails that use made-up values only.
2. Migration `0007`, sealed proposals, the Reads confirmations mark and
   its refusals.
3. The confirmation sheet: paste, drop, `.eml` and PDF text extraction
   under limits; Tabidachi's own read, then the agent read with no
   tools; ghosts and accept, with private values written on accept.
4. MCP: the JSON-RPC handler, the MCP agent kind with tokens and trips,
   the tools, logging, limits and the config snippets.
5. Tests: `confirm_pg` against a stand-in model that returns a flight
   and a stay, including one made-up reference that must be dropped;
   `mcp_pg` drives `/mcp` as a client (initialize, list, context under
   two profiles, propose, another person's trip, a revoked token).
6. Browser check at 390 and 1440 px in both themes; docs
   (`docs/mcp.md` with the client configs).

### New dependencies

- `mail-parser` (Stalwart; MIME, encodings and attachments; no
  dependencies of its own).
- `pdf-extract` (pure Rust on `lopdf`).
- No MCP SDK (choice 4).

### Not in milestone 7

- Forwarding confirmations by email to an inbox address.
- Keeping the original file as an attachment.
- OCR of scanned PDFs.
- Writing over MCP, and MCP resources or prompts.
- Live push of MCP proposals to an open page.
- The today view and the offline share view (milestone 8).

### Choices for the owner

1. **What goes in**: pasted text, .eml, .ics and PDF (recommended;
   booking PDFs are common and `pdf-extract` is pure Rust, run with
   limits), or text, .eml and .ics only, with PDFs pasted as text.
2. **Reading without an agent**: Tabidachi reads schema.org markup and
   .ics itself first, and the agent reads only the rest (recommended;
   exact data, nothing sent anywhere, works with no agent at all), or the
   agent reads everything.
3. **Which agent reads confirmations**: one agent marked for it, a model
   endpoint that may see every class, run with no tools (recommended;
   the text cannot be redacted, so the agent must be trusted with all of
   it), or any agent allowed booking references, with the other classes
   masked by a pattern pass first (weaker: patterns miss names and
   addresses).
4. **MCP implementation**: our own small handler for four methods,
   stateless JSON over POST (recommended; no SDK churn and a small
   surface), or the `rmcp` SDK (more of the protocol, a large dependency
   that changes often).
5. **The confirmation itself**: purged 24 hours after it is read
   (recommended; the typed values are what you keep), or kept sealed as
   a private attachment to its plans.
6. **MCP agent scope**: trips picked per agent, with "All my trips" as
   an option (recommended), or every trip of its owner, like API tokens.

## Milestone 5 plan: planning from nothing (approved 2026-12-14, every choice as recommended)

**Goal.** Start a trip with nothing but a rough idea ("Japan, about two
weeks, maybe April, two of us") and get to a route you like with an
agent: stops and nights proposed as ghost stops on a Route view, accepted
or changed by hand, after which the days exist and the milestone 4 desk
fills them. The agent still never edits the trip itself.

**Done when:** the owner starts a blank trip from the trips list, fills
the brief, asks their local agent for a route, accepts part of it,
changes nights and order by hand, asks for one change ("fewer hotel
changes") and accepts that, then asks for ideas on one of the new stops;
the cloud agent's "What it was sent" for the same trip holds the brief
and no excluded value; and a route change that would drop a day holding
plans is shown as no longer possible instead of being applied.

Version: building starts by setting the workspace to `2.1.0-dev`; tag
`v2.0.0` on the release-prep commit first.

### The trip brief

What the contract calls the trip brief, edited in a sheet from the trip
head ("Brief") and shown at the top of the Route view:

- **Where**: free words ("Japan", "Northern Italy and a bit of Slovenia").
- **How long**: about N nights, or a range (12 to 16); dates, once set,
  rule.
- **When**: months or a season ("April", "late spring") while there are
  no dates.
- **Who** (choice 2): adults, and children's ages.
- **Must-sees** and **things to avoid**: short lists.
- **Notes**: free text.

The brief is trip data like notes: in the export and the API, never on
share links (it is planning material). It goes into every agent context
after the trip line, through the same caseless placeholder pass as all
other text, so a hidden value typed into it still never reaches an agent
that may not see it.

### Home (choice 4)

A home place per trip (searched like any place): where the route starts
and ends, shown on the route map, and in the context so the agent can
reason about the flights in and out. A person's default home in Settings
fills it in for new trips. A home is a place, not a private value; its
area and country go to agents, its street never (places from a search
have none). v1's `homeLocation` stays a report line with the name to
look up.

### Blank trips

The trips list's start form gains "Not sure where yet? Plan it with an
agent": where, how long, when. That makes a trip with **no stops** (the
route may be empty; days follow stops as now) and opens it on the Route
view with the brief filled in and the Ask sheet's route presets. The
head shows the horizon motif without a photo until the first stop has
one. The existing "first stop" form stays for trips you already know.

### The Route view (choice 1)

The trip page gets two views as tabs in the head: **Route** and **Days**
(today's page). Route shows:

- the route map: home, then the stops numbered in order, joined by
  lines, then home again (the map renderer already draws lines and
  numbered markers);
- the stops as a list: name, nights with minus and plus, Move earlier
  and Move later (buttons, as stops move today), Remove with Undo, Add a
  stop between two others; dates under each stop once the trip has a
  start date;
- the total against the brief ("13 of about 14 nights") and the
  straight-line distance between neighbors (choice 3), "about 370 km";
- pending route proposals as ghost stops (below).

A trip with no stops opens on Route; every other trip keeps opening on
Days. Paper prints Days, as now.

### Route proposals

The agent's change list gains route operations, resolved and validated in
core like the plan ones:

- `add_stop {name, nights, after, place}` (a new stop gets a handle
  `n1`, `n2` that later changes in the same proposal may use);
- `set_nights {stop, nights}`, `move_stop {stop, after}`,
  `remove_stop {stop}`.

Refused when made: removing or shrinking a stop with a booked or held
stay, or with plans on the days it would lose (the applier's own rule),
more than the trip's day limit, a placeholder in a name. A new stop's
place is looked up by name near its neighbors (Nominatim, as quick add
does), and its cover is looked up when it is accepted, as for a stop
added by hand.

They show on the Route view as ghost stops: dashed cards for added
stops, "3 to 2 nights" on changed ones, a struck-through name on removed
ones, an arrow for a move; Days shows a one-line bar ("Proposes route
changes: see Route"). Accept all, or each change (choice 5): a change
that uses a stop the proposal adds waits for that one ("Accept Add
Hiroshima first"). Every accept goes through the ordinary applier as
`agent:<name>`, so a change that no longer fits is shown with the
applier's reason.

### Context and asks

- The context gains the brief, home, and for each stop the straight-line
  distance from the previous one; a trip with no stops says so.
- A new focus, **route** (from the Route view), sends every stop with its
  nights, stay status and how many plans each day holds (so the agent
  knows what is costly to move), and day summaries only.
- Route presets: "Suggest a route", "Fewer hotel changes", "Fit it into
  the brief's nights", "Add a base for day trips", "Is this route
  realistic?".
- The system prompt adds the route rules (keep booked stays, keep days
  with plans, say how to travel between stops in the summary); the
  Hermes answer format adds the route operations.
- Tools stay as they are: `guide` covers countries and regions;
  `places_near` needs a stop with a place.

### Tables (`0006_brief.sql`)

`trips.brief` (jsonb, core `brief::Brief`) and `trips.home` (a place),
both written through `SetTrip` so they are journaled; `users.home` (a
place, the default). The trip document gains `brief` and `home`
(optional, so older files still import).

### Steps

1. Core: `Brief`, `SetTrip` with brief and home, the document fields,
   empty routes; the route operations in `agent::proposal` with new-stop
   handles and their refusals; context for the brief, home, distances
   and the route focus; the no-UUID and no-excluded-value tests extended
   to briefs and blank trips.
2. Migration `0006`, the brief sheet, home in Settings and on trips,
   blank trips from the trips list.
3. The Route view: tabs, the stop list with nights and moves, the route
   map with home and lines, totals and distances.
4. Route proposals: storing, ghost stops, accept all or each with
   dependencies, place lookup and covers on accept; the Days bar.
5. Asks from the Route view: presets, the prompt and Hermes format; the
   stand-in model in the tests proposes a route for a blank trip and a
   change that would drop a day with plans.
6. Browser check at 390 and 1440 px in both themes against the stand-in
   model; docs.

### New dependencies

None expected.

### Not in milestone 5

Pasted confirmations and the MCP server (milestone 6), the today view and
offline share view (milestone 7), road or rail routing and travel times,
flight and price search, two routes side by side (ask again, or answer
the agent's one question), a Book view.

### Choices for the owner (answered 2026-12-14: all as recommended)

1. **Views**: Route and Days as two tabs (recommended; the contract's
   five phases collapse to what exists: Book is Days with its booking
   chips and Travel is milestone 7), or all five phase views now, three
   of them thin.
2. **Who in the brief**: adults and children's ages only (recommended;
   names are the `travelers` class and stay private values), or a free
   "who is going" line passed through the private scan.
3. **Distances between stops**: straight-line kilometers computed here,
   with the agent naming the way to travel in its summary (recommended;
   nothing new leaves the server and no service to run), or a routing
   service (OSRM or Valhalla at a configurable address) for road times;
   neither knows trains, which is most of the use.
4. **Home**: a home place per trip with a default in Settings
   (recommended; the route starts and ends somewhere real), or no home,
   and the flights in and out stay plans.
5. **Accepting route changes**: each change on its own, with added stops
   accepted before changes that use them (recommended; the same as plan
   changes in milestone 4), or a route proposal is all or nothing and you
   adjust by hand afterwards (simpler, but one wrong stop costs the
   whole route).

## Milestone 4 plan: the agent desk (approved 2026-12-14, every choice as recommended, plus Hermes)

**Goal.** You bring an agent, ask it from the thing you are looking at,
and get proposals you place or dismiss: idea cards on a stop's board and
small batches of changes shown as ghost items. The agent never writes the
itinerary, never sees a private class its profile excludes, and cannot
pass a private value to Tabidachi's tools.

**Done when:** the owner connects their llama-swap agent (local, every
class) and one cloud agent (no class); asks "ideas near my hotel" on a
stop and "fill this afternoon" on a day of a real trip; places two ideas
and accepts part of a change batch; reads the context each agent was
sent and finds no excluded value in the cloud one; and sees a tripwire
refusal when the agent is told to search for a booking reference.

### Agents (Settings, Agents)

Two kinds (the second added by the owner on approval, 2026-12-14):

- **A model endpoint** (OpenAI compatible): Tabidachi runs the loop and
  offers its own tools, as below.
- **A Hermes agent** (Nous Research's Hermes Agent, through its native
  API: `GET /v1/capabilities`, `POST /v1/runs`, `GET /v1/runs/{id}/events`
  over SSE, `POST /v1/runs/{id}/stop`; a `/p/<profile>` base URL picks a
  Hermes profile). Hermes runs its own loop with its own tools, so
  Tabidachi sends the same built context and asks for the answer as one
  fenced `tabidachi` JSON block (ideas, changes, a question), which is
  validated exactly like the propose tools' arguments and repaired once
  in the same Hermes session when it does not read. Each ask is a new
  Hermes session titled after it, so the owner sees it in Hermes too.
  Hermes's approval requests (a command it wants to run) are declined by
  Tabidachi and shown in the panel: approvals belong in Hermes's own
  apps. The tripwire cannot see Hermes's own tool calls (the contract's
  honest warning, said again on its form); its disclosure profile
  defaults to **no class**, whatever its location, because it reaches
  the web with tools Tabidachi does not see. Connecting checks
  `/v1/capabilities` and refuses a Hermes without auth or without run
  submission, run events and run stop. Hermes can additionally use
  Tabidachi over MCP in milestone 6.

- Per person (choice 1): a name, the OpenAI-compatible base URL, the
  model, an optional API key (sealed, never shown again, replaceable),
  and the **declared** facts: runs `local` or `cloud`, reaches the web
  or not, and its disclosure profile (the classes it may see; defaults
  from the contract: local every class, cloud none, both editable).
  Nothing is inferred from the URL; "Check connection" lists the
  endpoint's models and changes no fact.
- One agent is the default for asks; the panel can switch per ask.
- The honest warning (contract, "Privacy") is on the agent form and in
  the panel, worded for the agent's declared facts.

### Context (core, `context`)

- Built from typed fields, never copied: the trip, its stops (name,
  area, nights, dates, zone, stay name and area), the days around the
  ask, their plans (kind, title, times, place and area), the ideas
  already on the board (so it does not repeat them), and the traveler
  profile (choice 2). Prompts name nodes by handles (`s2`, `d5`,
  `d5i3`, `i4` for an idea), never ids; a test fails on any UUID in a
  rendering.
- Private values in the profile's classes are written in; the others
  become stable placeholders (`[booking ref 1]`). A test renders every
  fixture under every profile and fails if an excluded value appears.
- The ask's context decides the window: an item (its day and neighbors),
  a day ("this afternoon" from the clock or the plans), a stop (all its
  days and its board), the trip (stops and nights only).

### The tripwire (core, `tripwire`)

Every private value of the trip, normalized (case, spaces, separators,
and the same value with separators removed), checked against every
argument of every Tabidachi tool call before it runs, whatever the
profile. A hit is refused, the model is told why, and the panel shows a
line ("Refused: a search for a value marked private"). Values shorter
than four characters after normalizing are not checked (they would
match everything) and are listed as such in the agent settings.

### The loop (server, `agent`)

- OpenAI chat completions with tools, streamed. A long wait for the
  first byte (5 minutes, cold loads), 60 seconds between bytes, no total
  deadline; Stop cancels the request for real. At most 12 tool rounds an
  ask. One run per trip at a time; no trip lock is held across a model
  call (proposals are written under the lock afterwards, briefly).
- The panel streams over server-sent events (`/trips/{id}/runs/{run}`):
  server-rendered HTML fragments (the agent's text, tool lines,
  proposals) that `app.js` inserts; no client templating. SSE responses
  skip the compression layer (lesson kept; Traefik too, in
  `deploy/README.md`).
- Each run is a row: who, which agent, the context it was asked from,
  status, timing, tokens when reported. Its transcript (choice 3) is
  sealed and readable from the panel ("What it was sent"), so the owner
  can check a profile with their own eyes.

### Tools

| Tool | Source | Configured by |
|---|---|---|
| `places_near(near, kind, radius)` | Overpass (OSM) around a stop, stay or plan with a place | `TABIDACHI_OVERPASS_URL`, default the public instance, empty turns it off |
| `guide(destination)` | Wikivoyage's See, Do, Eat, Drink sections (MediaWiki API) | `TABIDACHI_WIKIVOYAGE_URL`, default en.wikivoyage.org, empty off |
| `search(query)` | SearXNG JSON | `TABIDACHI_SEARXNG_URL`, off unless set |
| `read_page(url)` | an HTTPS fetch: public addresses only (resolved, then checked; no redirects to private ones), 1 MB, text only | on when the agent is declared to reach the web |
| `propose_ideas`, `propose_changes`, `ask_choice` | the only output | always |

Tool answers are cached per argument for a day. `deploy/README.md`
lists what leaves the server for each tool, as it does for maps and
place search. An agent declared without web gets `places_near` and
`guide` only when their sources are on (they are lookups by place name,
not free queries) and never `search` or `read_page`.

### Proposals

- **Ideas** (`propose_ideas`): title, kind (sight, activity, food,
  day trip, shop, other), why it fits (one or two sentences), typical
  time, notes (opening, booking needed), and a place: a name the server
  looks up near the stop (Nominatim, the same rules as search) or an OSM
  object from `places_near`. Cards collect on the stop's **Ideas board**
  (below its banner): put on a day (drag, or the "Put on" menu with the
  days by name), keep, or dismiss (Undo in the notice). Putting an idea
  on a day is an ordinary `AddItem` with its place, journaled as you,
  with the idea linked. A photo comes from the cover pipeline in the
  background (Wikipedia lead photo, then Commons), never hotlinked.
- **Changes** (`propose_changes`): a small batch in handles, limited to
  the days (choice 4): add, edit, move or remove plans, and day labels
  and notes; at most 20 ops. The server resolves handles, validates the
  batch against the current trip and, if any op is refused, sends the
  reasons back once for a repaired batch (lesson kept). Shown in place as
  ghost items (added dashed, edited with the old value struck, removed
  faded), with Accept all, accept per op, or Dismiss. Accepting
  re-validates against the trip as it is then; what no longer applies is
  named, never forced. Applied through `trips::change` with the actor
  `agent:<name>`, so the journal says who proposed it.
- **One question** (`ask_choice`): a question with two to four short
  answers, shown as buttons on the run; choosing one continues the run
  with the answer. At most one per run.

### The panel

Opens as the sheet (right on a laptop, bottom on a phone) from: a stop
("Ideas for Kyoto", "Near where I stay", "A rainy day"), a day ("Fill
this day", "Fill the afternoon", "Something for the evening"), a plan
("Alternatives", "What is near"), and the trip's head ("Look over the
trip"). Each preset is a sentence you can edit before sending; free text
is always there. The panel shows the agent, its declared facts and the
classes it sees, then the run: text, tool lines, proposals, and the
question if asked. Earlier runs of the same context are listed below.

### Also in this milestone

- **The note scan in the editor** (from milestone 3): saving a plan's
  or day's notes runs `private::scan`; a hit shows "Move to private?"
  in the notice with the value's class, never moved on its own.
- **v1 day options as ideas** (choice 5): an imported trip whose kept
  file has unselected options offers "Turn v1 options into ideas" once;
  their notes blocks stay until you remove them.
- **The traveler profile** (choice 2): interests as chips (a fixed list
  plus your own), pace, budget feel, mobility, food needs; one per
  person, in Settings, read into every context.

### Tables (`0004_agents.sql`)

`agents` (owner, name, base URL, model, sealed key, `location`,
`web`, classes, default, created), `agent_runs` (trip, user, agent,
context kind and handle, ask, status, sealed transcript, started,
finished, tokens), `ideas` (trip, stop, run, title, kind, why, minutes,
notes, place, image, status new, kept, placed or dismissed, the item it
became), `proposals` (trip, run, summary, ops as JSON in ids, status
pending, accepted, partly accepted or dismissed, which ops were
accepted), `traveler_profiles` (user, interests, pace, budget, mobility,
food).

### Steps

1. Core: handles, context building per profile, placeholders, the
   tripwire, the agent op subset and its resolution; the no-UUID and
   no-excluded-value tests over every fixture and profile.
2. Migration `0004`, agents in Settings (sealed keys, declared facts,
   Check connection), the traveler profile.
3. The loop: the streaming client, timeouts, Stop, the run row and its
   sealed transcript; a stand-in OpenAI-compatible server in the tests
   that plays scripted tool calls.
4. Tools with stand-in servers (Overpass, Wikivoyage, SearXNG) and
   `read_page`'s address checks; the tripwire on every call.
5. The panel: presets per context, SSE, the run view, "What it was
   sent".
6. Ideas: the board, Put on, keep, dismiss, Undo, photos.
7. Changes as ghost items: accept all or per op, re-validation, one
   repair; `ask_choice`.
8. The note scan in the editor; v1 options as ideas (choice 5).

Each step ends green with the browser check at 390 and 1440 px in both
themes; from step 3 the check runs against the stand-in model, so it is
the same every time. The owner's real agents are the exit criteria.

### New dependencies

None expected: reqwest's `stream` feature for the model and SSE, and a
small HTML-to-text pass of our own for `read_page` (a parser crate only
if the owner's pages prove it necessary). Checked by `cargo deny`.

### Not in milestone 4

The trip brief, the Sketch view and stop or night changes by an agent
(milestone 5), pasted confirmations and the MCP server (milestone 6),
agents shared by an admin with everyone, voice, images sent to models.

### Choices for the owner (answered 2026-12-14: all as recommended)

Answered 2026-12-14 ("go with your recommendations ... also make sure we
can connect with a hermes agent"): every choice as recommended, and the
Hermes agent kind above.

1. **Who sets up agents**: each person their own (recommended; a key is
   personal, and the profile is a personal decision), or an admin can
   also offer an agent to everyone on the server (one llama-swap for the
   household; the person still picks its profile).
2. **Traveler profile now**: bring the profile forward from milestone 5
   (recommended; without interests, ideas are generic and the desk has
   nothing to "learn what you like" from), or keep it for milestone 5
   and let asks carry their own wording.
3. **Run transcripts**: keep each run's transcript sealed with the trip,
   readable as "What it was sent" (recommended; the only way to check a
   profile by looking, and to see why something was suggested), or keep
   only the proposals and a one-line summary.
4. **What changes may touch**: plans and day notes only (recommended;
   stops and nights are the Sketch view's, milestone 5, where a route
   proposal needs its own review), or stops and nights too.
5. **v1 options**: offer "Turn v1 options into ideas" on imported trips
   (recommended; milestone 3 kept the files for this), or leave them as
   the day notes they are.

## Milestone 3 plan: bring trips in, take them out (approved 2026-12-14, every choice as recommended)

**Goal.** Every v1 trip moves over with nothing lost silently, every v2
trip can leave as a file, a link or an API answer, and each of those exits
shows private values only by an explicit choice. One document format
serves export, re-import and the API, so there is one shape to keep
right.

**Done when:** the owner imports all of their v1 exports and understands
every line of each import report; downloads a v2 export and imports it on
a fresh instance into the same trip; sends a share link that a companion
opens on a phone without an account; and reads a trip with `curl` and an
API token.

### The trip document (core, `document`)

v2's own versioned JSON: `{"format": "tabidachi-trip", "version": 2,
...}`, built from the snapshot (`Trip`) plus places, stays, bookings,
covers (source, author, license, source URL; never image bytes) and,
when asked for, private values with their class and label. Ids are kept,
so a re-import can recognize a trip it already has. Serialized by one
module with `deny_unknown_fields` on the way in; a round-trip test
(snapshot to document to snapshot) runs on every fixture. `docs/api.md`
describes it, as the API returns the same document.

### v1 import (core, `import::v1`)

Amends the "v1 import" section above where it differs; that section is
kept as written.

- **Pure and complete**: v1 JSON in; out come the `Op`s that build the
  trip, the places to create, the private values (sealed by the server)
  and the **report**. The server applies them in one batch through the
  ordinary applier, journaled with the actor `import`, so an imported
  trip obeys the same rules as one typed by hand.
- **Days**: v2 day `n` is the trip's start date plus `n`. Every v1 day's
  events land on the v2 day with the same date; when two v1 legs share a
  boundary date, both days' events merge into the v2 day of the stop you
  sleep at, ordered by time. A gap between legs (nights that belong to no
  leg) extends the earlier stop and is reported. v1 day types become
  labels; v1 day notes become day notes.
- **Stops**: one per leg, nights from its dates, the time zone from v1's
  trip `timezone` (declared data, not inferred); the accommodation
  becomes the stay (check-in and check-out times, `bookingReference` to
  `booking_refs`, the address to `stay_addresses`, the neighborhood as
  the stay place's area). Accommodation events with check-in or
  check-out fold into the stay and are not duplicated.
- **Events**: `activity` to an activity item (a `meal` when the title
  says so, the quick-add word list); location, address and coordinates
  make a place (no OSM id; its zone from `tzf-rs`); `url`, `optional`,
  `duration` ("2h", "90 min"; otherwise into the notes);
  `ticketRequired` without a booking reference becomes a "Not booked"
  booking, with one a "Booked" booking. `transit` to a transit item with
  one leg: mode (`shinkansen`, `subway`, `tram` to train, `taxi` to car,
  unknown to other), carrier, endpoints with codes and coordinates, an
  arrival earlier than its departure gets `+1` and a report line;
  `flightNumber` to `flight_numbers`. `trackFlight` and event images are
  dropped and counted in the report.
- **Day options**: the selected option's events become items; every
  other option becomes a block in the day's notes ("Option: title,
  location, its events as lines"), choice 1.
- **Phrasebooks** come along as the trip's phrasebook extra (choice 2).
- **Partial, never silent** (as the contract says): anything that does
  not parse stays as text in the nearest notes and is a report line;
  unknown fields are counted, never fatal. Only a file that is not v1 at
  all (no `legs`, not JSON) is refused, with the reason.
- **Likely private values**: notes are scanned (`private::scan`: PNR and
  booking-code shapes, flight numbers, emails, phone numbers, card-like
  numbers). Each hit is a report line with "Move to private" (class
  suggested, never moved on its own). The same scan reaches the note
  fields of the editor in milestone 4, when agents make it matter.
- **Fixtures**: made-up v1 trips covering every field and the loose
  shapes v1's LLM prompt produced ("late March", coordinates as prose,
  missing end dates), committed with expected reports. The owner's real
  exports stay out of the repository: `tabidachi import-v1 --check FILE`
  prints the report's structure (counts per line kind, never values), so
  they can be tried on the owner's machine.

### Import and export (server)

- **Import** (`/trips/import`, from the trips list): upload a `.json` or
  paste it (5 MB at most). The file is kept sealed in `imports` (24 hours
  while pending, choice 3 for after); the preview renders the converted
  trip with the ordinary itinerary markup, read-only, beside the report.
  "Import" creates the trip; "Cancel" deletes the pending file. A v2
  document with a trip id you already have asks "Import as a copy" or
  "Replace" (the whole trip at once, so it asks first, like
  deleting a trip).
- **Covers on import**: v1's images sit behind v1's sign-in, so they are
  not fetched; every stop looks a cover up like a new stop does, and the
  report says so. v2 documents carry cover credits but no images, so they
  do the same.
- **Export**: "Download" in the trip's head: the trip document, with a
  checkbox "Include private values" (choice 4). The file name is the
  slugged title and the date.

### Share links

- Made in a sheet from the trip's head: a name ("For Mira"), an optional
  expiry, and the **private classes the link shows** (choice 5; default
  none). Listed there with last use and a Revoke button. Tokens
  `tbv_` + 256 bits, stored as SHA-256 only (as invites and sessions).
- `/s/{token}`: the itinerary markup with no controls, the share
  layout (no sidebar, the trip's title in the page head), covers and
  maps through `/s/{token}/images/...` and `/s/{token}/maps/...`, private
  values shown only for the link's classes, masked chips otherwise.
  `X-Robots-Tag: noindex`, `Referrer-Policy: no-referrer`, the same CSP,
  rate-limited per address, a revoked or expired link answers 404 like an
  unknown one. Printing works the same as for the owner.
- The share view is read-only and needs no account. Offline use waits for
  milestone 7.

### The read-only API (`/api/v1`)

- **Tokens** in Settings: a name, the private classes they may read
  (choice 5; default none), last use, Revoke. `tbt_` + 256 bits, hash
  only, `Authorization: Bearer`. Read-only by construction: the API
  router has no write routes.
- `GET /api/v1/trips` (summaries), `GET /api/v1/trips/{id}` (the trip
  document, private values only for the token's classes),
  `GET /api/v1/images/{id}/{width}`, `GET /api/v1/share/{token}` (a
  shared trip as a document, for the Android app opening a link).
  JSON errors, no cookies, CORS off.
- `tabidachi-android` moves to this API when it is next worked on
  (settled answer 3); nothing here is shaped for v1.

### Tables (`0003_exchange.sql`)

`imports` (owner, status pending or done, sealed source, kind v1 or v2,
the report as JSON, the trip it made, created and expiry times),
`trip_shares` (trip, name, token hash, classes, expiry, last used,
revoked), `api_tokens` (owner, name, token hash, classes, last used,
revoked), `extras` (trip, kind `phrasebook`, a JSON body validated by
core), and `places.address`.

### Steps

1. Core: the trip document and its round trip; `private::scan`.
2. Core: `import::v1` with the fixtures and expected reports; the
   `import-v1 --check` command.
3. Migration `0003`, the import flow (upload, preview, report actions,
   confirm), v2 re-import.
4. Export.
5. Share links: the sheet, the public view, share-scoped images and maps.
6. API tokens and `/api/v1`; `docs/api.md`.
7. Phrasebooks: a read-only section on the trip page, the share view and
   print (if choice 2 is yes).

Each step ends green as before, with the browser check at 390 and 1440 px
in both themes; step 5 adds the share view signed out, step 6 a `curl`
run in the tests.

### Not in milestone 3

A write API, v1 export, editing phrasebooks or other extras, agents and
ideas (milestone 4), the MCP server (milestone 6), offline share views
(milestone 7), companions with accounts.

### Choices for the owner (answered 2026-12-14: all as recommended)

1. **v1 day options**: the selected option becomes items and the others
   become notes on the day (recommended; nothing is lost and it reads
   well in print), or hold them back until milestone 4 turns them into
   idea cards (cleaner, but invisible until then).
2. **Phrasebooks**: bring them across now as a read-only section on the
   trip, share view and print (recommended; small, and v1 users have
   them), or keep them in the import until extras are editable.
3. **Keep the original file**: keep each imported file, sealed, until
   its trip is deleted (recommended; milestone 4 can then turn day options
   into idea cards and a report can be read again), or delete it as soon
   as the import is confirmed (less private data at rest).
4. **Export and private values**: included by default with an opt-out
   (recommended; an export is your backup and how a trip moves servers),
   or left out by default with an opt-in.
5. **Share links and API tokens disclose by class**: each one names the
   private classes it may show, default none (recommended; the same
   model as agent profiles, and v1's links showed flight numbers to
   anyone with the link), or never show private values through either
   (simpler, but the Android app could then not show your own booking
   codes).

Answered 2026-12-14 ("go with your recommendations"): every choice as
recommended.

## Milestone 2 plan: the itinerary by hand (approved 2026-12-14, every choice as recommended)

Built 2026-12-14; kept as approved. Differences are in "Milestone 2
(built)".

**Goal.** You can type in a trip you already booked, quickly and without
dialogs, and the result is the visual itinerary this project is for:
covers, stop colors, a timeline per day, prints well. No agent yet, but
every edit already goes through the operation layer the agents will use
in milestone 4, so they inherit the same rules instead of a second path.

**Done when:** the owner enters a real past or upcoming trip (two or
more stops, a flight, a hotel with a booking reference, a few days of
plans) on the phone and on a laptop in under fifteen minutes, without
reading instructions, and prints it.

### How the trip is shaped

- **A day belongs to the stop where you sleep that night.** A trip of
  stops with nights has `sum(nights) + 1` days; the last one is the way
  home and belongs to no stop. Moving between stops happens on the first
  day of the next stop, so a "travel day" is simply a day whose first
  item is transit. v1's day types (arrival, departure, travel, rest,
  flexible) become an optional label.
- **Dates may stay open.** `trips.start_date` is nullable; until it is
  set, days read "Day 3" with no weekday. Setting it later dates every
  day at once. Nights per stop are the source of truth, never dates per
  stop, so changing one stop's nights moves everything after it, which
  is what a person means.
- **Changing nights never loses plans.** Fewer nights remove days from
  the end of that stop; a removed day that holds items is refused with
  a reason ("Day 6 has 3 plans; move them first"), and the day's Move
  menu offers where to.
- **Times are local.** Item times are civil `TIME` in their stop's time
  zone; a transit leg carries its own date, time and zone at each end
  (`KL861` leaves AMS 11:55 Europe/Amsterdam, lands KIX 08:35+1
  Asia/Tokyo). The trip page shows local times only; durations across
  zones are computed, never typed.
- **Order in a day:** items with a time are ordered by it; items without
  one sit where you put them (a sort key between neighbors). Dragging a
  timed item within its day is not offered; changing its time moves it.
  (Choice 4.)
- **The stay is the stop's, not a day's.** A stop has its stay (a
  `booking` of kind lodging with place, check-in and check-out) shown on
  the stop banner; check-in and check-out appear on their days as
  derived timeline rows, never as items to keep in step by hand.

### Operations (core) and the applier (server)

Every change, by hand now and by an agent later, is a typed `Op` in
`tabidachi-core::ops` (`deny_unknown_fields`): `SetTrip`, `AddStop`,
`MoveStop`, `SetStop` (name, place, nights, time zone), `RemoveStop`,
`SetDay` (label, notes), `AddItem`, `SetItem`, `MoveItem` (to a day,
before or after an item), `RemoveItem`, `RestoreItem`, `SetStay`,
`SetPrivate`, `ClearPrivate`. Core validates each against a snapshot
of the trip (pure, no IO) and returns the rows it changes; the server
applies them in one transaction under `pg_advisory_xact_lock(trip)`, so
there is one writer per trip. Each applied batch is a row in
`trip_changes` (who, `you` now and an agent later, the ops as JSON,
when): the provenance milestone 4 shows next to agent edits, and
nothing reads it back to rebuild the itinerary.

Stale forms: every row carries `version`; a sheet posts the version it
showed, and a mismatch is refused ("This changed in another tab; here
is the current version") rather than overwriting it.

### Tables (`0002_trips.sql`)

`trips` (owner, title, nullable `start_date`, home place, cover,
accent, `version`), `places` (name, area, country, `lat`/`lon` as
`DOUBLE PRECISION`, OSM type and id, address, suggested zone; shared
per owner, deduplicated by OSM id), `stops` (trip, sort key, place,
display name, nights, IANA zone, cover, accent), `days` (trip, stop or
NULL for the way home, index maintained by the applier, label, notes),
`items` (day, kind `activity | meal | transit | note`, title, start and
end `TIME`, duration, place, notes, URL, `optional`, sort key,
`deleted_at`), `transit_legs` (item, sequence, mode, carrier, from and
to place or name, local date, time and zone at each end), `bookings`
(trip, kind, status `idea | held | booked | cancelled`, provider,
check-in and check-out for lodging; linked to a stop's stay or to
items), `private_values` (trip, owner kind and id, class, label,
`sealed bytea`; XChaCha20 with the row id and class as associated
data), `images` (source, source page, author, license, size, accent,
file name). Every read is scoped by owner in its `WHERE`; another
person's trip is a 404. Ideas, extras, travelers and share links come
in later milestones.

### Pages

- **Trips**: cards (cover, stop colors, dates or "10 days, dates open",
  stop count, "in 104 days" or "last summer"), upcoming first, then
  past. **New trip** asks for one thing, where (a place search), and
  optionally dates; the title defaults to the place and can be edited
  in place. You land on the trip page. No wizard.
- **The trip page is the itinerary and the editor.** Hero with the
  cover and title; a **route strip** (each stop as a colored chip with
  its nights, in order; tap to jump, drag or "Move earlier/later" to
  reorder, "+" between stops to add one); then per stop a banner (cover,
  its accent, the stay card) and its days as timelines with sticky day
  headers. Text you can change (title, dates, labels, notes) is edited
  in place: click, a small form swaps in, Enter saves.
- **Quick add** at the end of every day: one line, Enter adds, focus
  stays for the next line. Core's parser understands a time or range
  (`10:00`, `10-12`, `19:30 dinner`), a flight shape (`KL861 AMS 11:55
  KIX 08:35+1`, the flight number going into a private value), a train
  or bus prefix (`train 14:05 Kyoto to Nara`), and meal words
  (breakfast, lunch, dinner) for the kind. Anything it does not
  understand becomes an activity titled with the whole line: it never
  refuses and never guesses silently (the item's kind icon is a menu
  to change it).
- **The item sheet**: click an item, a sheet slides in (right side on a
  laptop, bottom on a phone) with only its kind's fields, a place
  search, booking status, and private fields. It is the same place the
  agent panel opens in milestone 4.
- **Private values** show masked (`•••• 7Q2B` style: a lock and the
  last characters) with a Reveal button per value; revealing is a
  request, so nothing private sits in the page until asked for.
- **Moving**: drag an item onto another day (vanilla HTML drag and drop
  in `app.js`, no library) or use its "Move to..." menu, which lists the
  days by name and is the keyboard and touch path.
- **Deleting** an item or stop is immediate with **Undo** in the notice
  (soft delete, purged after a day), instead of a confirmation for
  every click (choice 3). Deleting a trip asks first.
- **Print**: a print stylesheet on the same page: no shell or editing
  controls, one stop per page start, days not split across pages,
  private values masked unless "Print booking details" is ticked.

### Places and time zones

**Lookups are explicit** (amends "Entering a trip" above, which said
quick add looks places up by itself): the quick-add line is saved
without any network call, and a place search runs only when you search
in a place field or press "Find on map" on an item. A quick-add line
can name people or plans ("dinner with Marco"); sending every line to
a third party by default is the wrong trade for this project. Search
goes to Nominatim (`TABIDACHI_NOMINATIM_URL`, default the public
instance; one request a second, process-wide; a generic User-Agent
naming Tabidachi only; results cached), biased to the current stop's
area. A stop's time zone is **suggested** from its coordinates with an
offline boundary table (the `tzf-rs` crate, no network) and confirmed
by you; never applied silently.

### Covers and accents

On a new trip or stop the server looks for a cover once, in order:
Pexels and Unsplash when their keys are set (`TABIDACHI_PEXELS_KEY`,
`TABIDACHI_UNSPLASH_KEY`), then Wikimedia Commons, which needs no key
(choice 2). Images are downloaded by the server from those providers'
hosts only, re-encoded (JPEG or WebP, a few sizes), stored under
`TABIDACHI_DATA_DIR` (the image's first volume, `/data`) and served
from our own origin with their credit and license shown. "Change
cover" opens a search grid through the same path, plus **upload your
own photo** (choice 3): re-encoded on the server, so location and
camera metadata never survive. The **accent** is taken from the image
when it is stored (the most vivid of its main colors, adjusted until
text on its wash meets WCAG AA in both themes) and saved with it; a
stop without a cover gets one from a fixed set by its position, so
neighbors differ.

### Maps (choice 1)

Recommended: a **static map per stop and per day**, drawn by the
server. It fetches OpenStreetMap tiles (cached on disk, the tile
policy's User-Agent and limits respected), composes them with the
`image` crate, and draws numbered markers in the stop's accent that
match the timeline's numbers. One image, no map library, no script, no
CSP change, and it prints. Interactive maps can come later
(milestone 7). It is the last step, so it can move to milestone 3
without holding the rest up.

### Steps

1. Core: the trip snapshot, `Op`s and validation, the day flow from
   nights, ordering, quick-add parsing (table tests, many lines).
2. Migration `0002`, store, the applier (lock, versions, journal),
   private values sealed; Postgres tests incl. two writers racing.
3. Trips list, new trip, the read-only trip page from a demo seed
   (`tests/demo_seed.rs`, a made-up Japan trip with public places),
   checked in the browser before any editing exists.
4. Editing: in place, quick add, the item sheet, private values with
   Reveal, stops and nights, Undo.
5. Moving: drag and the Move menu.
6. Place search and time zone suggestions (`reqwest` arrives here, with
   a client that only talks to configured hosts).
7. Covers, uploads and accents; the data volume in compose.
8. Print stylesheet.
9. Static maps (choice 1).

Each step ends green: fmt, clippy, tests, and from step 3 the headless
browser check at 390 and 1440 px in both themes.

### New dependencies

`reqwest` (rustls on ring, as in Converge), `image` (JPEG, PNG, WebP
only), `tzf-rs` 2.3 (MIT, checked 2026-12-14; its boundary data comes
from OpenStreetMap through timezone-boundary-builder under the ODbL, so
an attribution line goes on the About section of Settings, next to the
map tiles' "© OpenStreetMap contributors"), axum's `multipart` feature
for uploads. All checked by `cargo deny`.

### Not in milestone 2

Agents, ideas and proposals (milestone 4), share links, export and the
v1 import (milestone 3), travelers and companions, phrasebooks and
other extras, offline use, interactive maps.

### Choices for the owner (answered 2026-12-14: all as recommended)

1. **Maps**: static server-drawn maps per stop and day as the last step
   (recommended), interactive maps later instead, or no maps until
   milestone 7.
2. **Cover sources**: Wikimedia Commons by default with no key, plus
   Pexels and Unsplash when keys are set (recommended), or only
   key-based providers (prettier, but nothing without a key).
3. **Undo instead of confirmations** for deleting items and stops
   (recommended; confirmations stay for deleting a whole trip), and
   **photo uploads** in this milestone (recommended, metadata stripped).
4. **Ordering**: timed items follow their time and untimed ones go where
   you drop them (recommended), or fully manual order where a time is
   only a label.
5. **Explicit place lookups** (recommended, above), or automatic lookups
   from every quick-add line as the contract first said.

## Choices for the owner (answered 2026-12-14, kept for the record)

1. **The product idea**: the travel agency desk (D) as described, or a
   different balance?
2. **License**: v1 was GPL-2.0; CDRack server is AGPL-3.0, Converge
   GPL-3.0-or-later. Recommended: AGPL-3.0-or-later, since this is a
   network service.
3. **Android**: the API follows v2's own model (settled with the data
   model, 2026-12-14). The open part: does the existing
   `tabidachi-android` app need to keep working in the meantime? If so,
   a read-only compatibility endpoint can convert v2 trips to v1's shape
   (the import mapping run backwards, lossy). Recommended: no, update
   the app to the new API when it is next worked on.
4. **Repository**: v2 replaces v1 in the same GitHub repo
   (`xblackbytesx/tabidachi`, as a new major version), or a new repo?
5. **Maps**: OpenStreetMap tiles fetched and cached by the server
   (simple; OSM's tile policy allows light use), or a self-hosted PMTiles
   file (fully private, a large download). Needed from milestone 2;
   recommended: the server cache, with PMTiles as a later option.

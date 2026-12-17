# Changelog

## 0.2.0 (2026-12-17)

### Added

- Plans can have a photo: activities and meals show a small square at the
  end of their card, larger in Preview, print and share links. Add one
  from the plan's sheet (search, pick or upload).
- The photo picker shows six photos to choose from, with "More photos"
  for the next six, for stop banners and plans alike.
- Photos arrive by themselves, in the background: an imported trip's
  stops get banners, and a plan at a place gets that place's own photo
  (from Wikidata or its Wikipedia article, never a guess from the plan's
  title). Putting an agent's idea on a day keeps its photo.
- Photos open in a viewer: tap a plan's photo, a stop's banner or the
  trip's cover to see it large, and step through every photo of the trip
  with the arrows, the arrow keys or a swipe.
- Agents can find photos: ask "Find photos for the stops and plans
  without one". A stop or plan without a photo gets it; for one that has
  a photo, the new one waits in "Waiting for you" to use or not.

### Changed

- Photo credits are no longer shown on banners and covers; each one waits
  behind the (i) in the photo viewer.
- Photo lookups go through one queue per server, a second apart and
  retried when a photo site asks to slow down, so a large import no
  longer trips its limits.
- Place search asks OpenStreetMap for the place's Wikidata id, which is
  how a place's own photo is found. Wikidata is a new outside service
  (asked with that id only).

## 0.1.1 (2026-12-16)

### Changed

- Agents are asked to write plainly: no em or en dashes as punctuation, no
  stock travel phrases ("hidden gem", "nestled", "vibrant" and the like),
  no exclamation marks or emoji.

### Fixed

- Importing a 1.x trip with a dash, yen sign or other non-ASCII
  character in the wrong place crashed the request (a 502 behind a
  proxy). The same mistake (cutting text by bytes) is fixed in stop
  colors and in how private values are hidden from agents.
- A bug in one request now answers with the error page and is logged,
  instead of dropping the connection.
- A `TABIDACHI_SECRET_KEY` made with `openssl rand -hex 32` failed with
  "must be 32 bytes, got 48". It is still refused (the key is base64
  only), but the error now says it looks like hex and gives the right
  command, `openssl rand -base64 32`.

## 0.1.0 (2026-12-16)

The first public release: a rewrite of Tabidachi 1.x in Rust and HTMX,
with its own database and its own version numbers. Moving from 1.x is an
export and import per trip, see
[docs/moving-from-v1.md](docs/moving-from-v1.md). From 0.1.0 on, the
image's `latest` tag is the rewrite: pin 1.x deployments first.

### Deploying

- `deploy/.env.example` holds every deploy setting; the root
  `.env.example` is only for the local `make up`.
- The example compose builds `DATABASE_URL` from `POSTGRES_USER`,
  `POSTGRES_PASSWORD` and `POSTGRES_DB`, gives Postgres only those, runs
  the app as `PUID:PGID` (1000 by default), and adds no Traefik
  middlewares: add your own with a label.

### Bounds, wishlist, draft

- A Wishlist tab: what you already know about the trip (where it starts
  and ends, the first and last day, fixed days such as a family visit or
  tickets for a set day), then ideas for the whole trip, before any stops.
  Mark each idea Want or Not for us; a map numbers them.
- Idea cards carry the official page (https only, shown with its site,
  never opened by the server) and whether tickets or a reservation are
  needed, with a short note.
- "Build a draft": an agent proposes the stops, nights and days from the
  ideas you want, grouped by area. The draft must keep the fixed days and
  the trip's dates, or it is not saved; ideas it could not fit are listed
  with a reason. Accepting it makes a fixed stay an "on hold" stay.
- "Plan it with an agent" asks for the outline: where, where it starts and
  ends, the dates, must-sees. Trips without stops open on the Wishlist.
- A trip can end somewhere other than where it starts; Route shows
  "Ends in" and the distance to it.
- A start or end town the place search does not find is kept in the
  brief's notes instead of being dropped.
- "Put on" offers the day whose plans are nearest the idea, else the least
  full day, instead of day 1.
- Idea photos are searched with the area ("Butchart Gardens, British
  Columbia"), so namesakes elsewhere are found less often.

### Calm trip view

- A stop's ideas wait in the agent column instead of filling the trip: the
  stop shows "3 ideas", which opens them there as compact cards. Put one
  on a day, or drag it there.
- An agent's proposed changes wait in the column too, under "Waiting for
  you"; the dashed changes still show in their days and on Route. The
  folded rail and, on narrower screens, a small floating button say how
  many are waiting.
- Deciding on an idea changes only that card: it folds to one line with
  Undo instead of the whole page moving.
- More opens as a menu over the page, and Title and dates in the side
  sheet, so the trip's head no longer grows.

### Trip layout, Preview

- The agent has its own column beside the trip on a wide screen, with the
  ask going or the panel for the tab you are on. Fold it into a small rail
  (a dot shows while an ask works); it stays as you left it. Narrower
  screens keep the panel as an overlay when you ask.
- Centered or full width: Centered shows the days one under another in a
  readable column, Full keeps the day grid. Toggle it beside the view
  tabs or in Settings, Look; it is remembered.
- Preview: the trip as it stands, without tools, ideas, proposals or
  suggestions.

### Stuck asks

- A running ask shows how long it has worked and its last progress
  ("last progress 40 min ago: Hermes used web_search"), and what Hermes
  says about the run. There is still no time limit.
- When Hermes says a run ended, or no longer knows it (it restarted), the
  ask ends with that instead of waiting forever.
- Asking while another ask runs on the trip shows that ask, wherever it
  was asked, with Stop it and send mine, Stop it and Open it.
- Hermes is told to stop its run whenever an ask ends early, so a
  forgotten run no longer blocks the next ask. After Stop, the panel says
  when Hermes has not let go yet, with Check again.
- When Hermes refuses because it runs as many asks as it allows, the
  panel lists the asks it still runs for you, each with Stop.
- A Hermes ask survives a Tabidachi restart and a dropped connection: it
  follows the same Hermes run again.

### Who is going, Maybe

- Must see and Nice to see, apart. Must-sees are firm: agents plan around
  them. Nice-to-sees are wishes: in when they fit the route and pace, fine
  to leave out. Both are asked when you start a trip from an outline, are
  in the brief, show on the Wishlist, and become ideas there when they are
  not on it yet.
- Who is going: adults, how many children, and their ages when known
  ("2 adults and 2 children"). Asked when you start a trip from an
  outline, shown and edited on the Wishlist, and in the brief.
- Maybe, between Want and Not for us: liked, but not now. Maybe ideas
  wait on a folded shelf under the wishlist, where you can still Want
  them or turn them down.
- Similar ideas are shown together under the agent's label ("Hikes near
  Banff") or their kind. After you Want one, the notice offers to put
  the others of that group on Maybe in one click, with Undo.
- Agents are told plainly what each choice means: Maybe and Not for us
  are never read as your taste, and every round of ideas brings new
  things rather than more of what is already there.
- Second chances: a draft may use a Maybe idea as a backup on a day with
  room, marked as such; and a light day shows Maybe ideas close by, with
  Put on.

### Fixed

- An agent that sent the same changes twice (again after the result, or
  to a second ask) showed two identical proposal bars; the second is no
  longer saved, and the agent is told it is already proposed.

### Planning from nothing

- Start a trip with only a rough idea ("Japan, about 9 nights, April"):
  it opens with no stops on the new Route tab, and an agent suggests a
  route as dashed stops you accept one by one or all at once.
- The trip brief: where, how long, when, who (adults and children's
  ages), must see, rather not, notes. Agents read it; share links never
  show it.
- The Route tab: stops in order with nights minus and plus, move,
  add after, remove with Undo; totals against the brief; straight-line
  distances; a route map from home and back.
- Home: set in Settings as the default for new trips, or per trip.
  Agents are told only the town.
- Agents can propose route changes: add a stop, change nights, move or
  remove a stop. Booked stays and days with plans stay as they are.
- New route presets in the Ask sheet: "Suggest a route", "Is this route
  realistic?", "Fewer hotel changes", "Fit it into the brief's nights",
  "Add a base for day trips".

### Polish

- The trips page leads with your trips; "New trip" opens both ways to
  start one in a sheet. A first visit still shows them on the page.
- The trip head keeps Title and dates, Ask and Share; Download, Print and
  Delete trip are under More.
- Share links and new API tokens have a Copy button.
- A journey's sheet asks its departure once, in the journey.
- The plan sheet's Ask sits in its head; idea cards say "Put on" once.
- Proposed day names read "Name this day: Temples, slowly".
- Interests in Settings are toggle chips; long radio labels wrap beside
  their radio; side-by-side fields line up; forms keep a readable width.
- Two agents may no longer share a name.
- Your own row on People has no role or access buttons.
- The not-found and other error pages have a heading and the sign-in look.
- Settings says when place search is off, instead of showing no way to
  set a home.
- "Canceled" in American spelling.
- Fixed: the trips page failed to load (error 500) once you had a trip
  with no stops yet, such as one started from a brief.

### Trips by hand

- Stops in route order with nights, days and plans (activities, meals,
  journeys with legs, notes), edited in place; quick add from one typed
  line ("10:00 Fushimi Inari"); drag plans between days.
- Places from OpenStreetMap search; time zones per stop and per journey
  leg; stays with check-in and check-out; booked, held or not booked.
- Cover photos looked up per stop (Wikipedia, Wikimedia Commons, Pexels
  with a key) or uploaded, with an accent color taken from each; stop and
  day maps from cached OpenStreetMap tiles; a print layout.
- Private values (booking references, flight numbers, travelers,
  addresses, contacts, money, private notes) are sealed at rest and
  shown masked.

### In and out

- Import a Tabidachi 1 export with a preview and a report; nothing is
  dropped silently, and likely private values in notes are offered to
  move into private fields.
- Download a trip as Tabidachi's own file and import it again, as a
  copy or in place.
- Share links for people without an account, choosing which private
  classes they show (none by default), with an expiry and Revoke.
- A read-only API (`/api/v1`, [docs/api.md](docs/api.md)) with bearer
  tokens scoped by private class.
- Phrasebooks from v1 on the trip, share links and paper.

### The agent desk

- Bring your own agent in Settings: an OpenAI-compatible endpoint (a
  local model or a cloud one) or a Hermes agent through its own API.
  You declare where it runs, whether it reaches the web, and which
  private classes it may see; keys are sealed.
- "You as a traveler": interests, pace, budget, mobility and food needs,
  read into every ask.
- Ask about the trip, a stop, a day or a plan; the run streams in, can
  be stopped, and may ask one question. "What it was sent" shows exactly
  what the agent received.
- Ideas land on the stop's board (put on a day, keep, dismiss); changes
  show as dashed ghost plans to accept one by one or all at once. The
  agent never edits the itinerary itself.
- Tools for agents: places near a point (Overpass), Wikivoyage guides,
  your SearXNG, and reading one public page. A tool call holding a
  private value is refused.
- Saving notes that look like they hold a booking code offers "Move to
  private"; v1 day options can become idea cards.

### Running it

- One container plus Postgres 17 behind Traefik; the first admin from
  the CLI, everyone else by invite. Configuration in
  [deploy/README.md](deploy/README.md), including what leaves the server.
- AGPL-3.0-or-later.

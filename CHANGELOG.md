# Changelog

## 2.0.0 (unreleased)

Tabidachi 2: a rewrite in Rust and HTMX with its own database. Moving
from 1 is an export and import per trip, see
[docs/moving-from-v1.md](docs/moving-from-v1.md). From this release on,
the image's `latest` tag is Tabidachi 2: pin v1 deployments first.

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
- Download a trip as Tabidachi 2's own file and import it again, as a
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

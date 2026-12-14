# Tabidachi 旅立ち

**tab·i·da·chi** | *noun* | Japanese: the act of setting off on a journey.

A self-hosted trip planner that ends in a beautiful, easy to follow
itinerary. Type in a trip you already booked, or start with nothing and
plan it with an AI agent you bring yourself. The agent suggests; you
decide what goes in.

This is Tabidachi 2, a rewrite in Rust and HTMX.

- **Trips by hand**: stops, nights, days and plans edited in place, quick
  add from one typed line, OpenStreetMap places, time zones per stop,
  cover photos, maps and a print layout.
- **Private by class**: booking references, flight numbers, addresses and
  the like are sealed at rest, and every share link, API token and agent
  sees only the classes you choose.
- **In and out**: import Tabidachi 1 exports with a report, download and
  re-import trips, share read-only links, a read-only API.
- **The agent desk**: bring an OpenAI-compatible model or a Hermes agent,
  ask about a stop or a day, and place the ideas and changes it proposes.
  It never edits the itinerary itself.
- **Planning from nothing**: start with a brief ("Japan, about 9 nights,
  April"), let an agent suggest a route on the Route tab, and accept the
  stops you want.

What changed in each release is in [CHANGELOG.md](CHANGELOG.md). Coming
from Tabidachi 1: [docs/moving-from-v1.md](docs/moving-from-v1.md). Every
decision behind the design is in [AGENTS.md](AGENTS.md).

## Development

Everything runs through Docker Compose; no local toolchain is needed.

```sh
make dev                                   # Postgres + hot-reloading server on :8080
make dev-admin EMAIL=you@example.com       # first account (in a second terminal)
make dev-password EMAIL=you@example.com    # its password (prompted)
make test                                  # all tests, including Postgres ones
make lint                                  # rustfmt, clippy -D warnings, cargo deny
```

Then open <http://localhost:8080>, sign in, and invite others under People.
The design reference is at `/design`.

## Deploying

See [deploy/README.md](deploy/README.md): the released image behind Traefik,
with Postgres 17.

## License

[AGPL-3.0-or-later](LICENSE).

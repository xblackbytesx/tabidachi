# Tabidachi 旅立ち

A self-hosted trip planner that ends in a beautiful, easy to follow
itinerary. Plan it with an AI agent you bring yourself; you decide what goes in.

[![CI](https://github.com/xblackbytesx/tabidachi/actions/workflows/ci.yml/badge.svg)](https://github.com/xblackbytesx/tabidachi/actions/workflows/ci.yml)
[![Release](https://github.com/xblackbytesx/tabidachi/actions/workflows/release.yml/badge.svg)](https://github.com/xblackbytesx/tabidachi/actions/workflows/release.yml)
[![Latest release](https://img.shields.io/github/v/release/xblackbytesx/tabidachi?sort=semver)](https://github.com/xblackbytesx/tabidachi/releases/latest)
[![License: AGPL v3](https://img.shields.io/badge/License-AGPL_v3-blue.svg)](LICENSE)
[![Docker image](https://img.shields.io/badge/ghcr.io-tabidachi-2496ED?logo=docker&logoColor=white)](https://github.com/xblackbytesx/tabidachi/pkgs/container/tabidachi)

![A trip to Japan on a laptop and a phone: the trip's cover, its stops, and the agent's ideas for Kyoto waiting in the column beside it](docs/screenshots/hero.png)

**tab·i·da·chi** | *noun* | Japanese: the act of setting off on a journey.

Type in a trip you already booked, or start with nothing more than "Japan,
about 11 nights, cherry blossom season". Either way you end up with one
page per trip: stops with their cover photos, days with times and maps,
stays and trains, and a phrasebook. Print it, or share it read-only with
whoever comes along.

An agent can help: one you run yourself (any OpenAI-compatible endpoint,
such as llama.cpp, Ollama or llama-swap), a cloud model, or a
[Hermes](https://github.com/NousResearch/hermes-agent) agent. It suggests
ideas and changes, and they wait beside the trip until you accept or
dismiss them. The agent never edits the itinerary itself.

## Highlights

<table>
<tr>
<td width="50%" valign="top">

**You stay in charge**<br>
Ideas and proposed changes wait in a column beside the trip. A proposed
plan shows dashed on its day until you accept it, and every decision has
an Undo.

</td>
<td width="50%" valign="top">

**Private by default**<br>
Booking references, flight numbers, addresses and the like are sealed at
rest. Each agent, share link and API token sees only the kinds you
choose, and none by default.

</td>
</tr>
<tr>
<td valign="top">

**From an idea to a route**<br>
Write a brief: where, how long, who's coming, must see and nice to see.
Sort the agent's ideas into Want, Maybe and Not for us, then let it draft
a route from the ones you want.

</td>
<td valign="top">

**An itinerary worth printing**<br>
Cover and plan photos that open large, a color per stop, maps of each stop and
day, times in each stop's own time zone, and a print layout that keeps
each day whole.

</td>
</tr>
</table>

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/proposal.png" alt="A day in Kyoto with the agent's proposed tea ceremony shown dashed in place, and its other ideas in the column"></td>
    <td width="50%"><img src="docs/screenshots/wishlist.png" alt="The Wishlist of a Hokkaido trip that is still a brief: its ideas on a map, grouped, one marked Wanted"></td>
  </tr>
  <tr>
    <td align="center"><sub>Proposed changes wait in their day</sub></td>
    <td align="center"><sub>A Wishlist before there is a route</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/route.png" alt="The Route tab: four stops on a map of Japan, nights per stop, booked stays"></td>
    <td><img src="docs/screenshots/preview-light.png" alt="The Preview in the light theme: the Kyoto stop with its cover photo, stay and map"></td>
  </tr>
  <tr>
    <td align="center"><sub>The route, against the brief</sub></td>
    <td align="center"><sub>Preview: the trip as it stands, nothing else</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/trips.png" alt="The trips list: Japan in spring and Hokkaido in winter"></td>
    <td><img src="docs/screenshots/phone-day.png" alt="Kyoto on a phone: its cover, stay, map and first day"></td>
  </tr>
  <tr>
    <td align="center"><sub>Your trips</sub></td>
    <td align="center"><sub>On a phone</sub></td>
  </tr>
</table>

## Features

**Trips by hand**
- Stops, nights, days and plans, edited in place. Drag plans between days.
- Quick add from one typed line, such as `19:30 dinner in Pontocho`.
- Places from OpenStreetMap, with maps per stop and per day.
- Each stop keeps its own time zone; a flight that lands the next day
  shows `+1`.
- Stays with check-in and check-out, journeys with legs (flight, train,
  bus, ferry), and whether each one is booked.
- Photos for each stop and for plans at a place, found in the background
  (Wikipedia, Wikidata, Wikimedia Commons, optionally Pexels), picked
  from six candidates, or uploaded, and opened large in a photo viewer
  (credits behind its (i)).
- Phrasebooks, a print layout, and a light and a dark theme.

**Planning with an agent**
- Ask about the whole trip, a stop or a day. Presets help you start, such
  as "Is this route realistic?" or "Where to eat near where I stay".
- Ideas arrive as cards that say what they are, how long they take and
  whether tickets are needed. Put one on a day, keep it for later, or
  dismiss it.
- Changes arrive as a proposal: accept them one by one or all at once.
- A brief, a Wishlist and fixed days (a festival, a family visit) guide
  the agent. It can draft a whole route, which you accept stop by stop.
- The agent's tools run on your server: places nearby, travel guides,
  your own SearXNG, reading one public page. A call that would send a
  private value out is refused.
- A Hermes run that hangs can be checked on, stopped and replaced from
  the column, without opening Hermes.

**Sharing and your data**
- Read-only share links, with a choice of which private details they show.
- Download a trip as one JSON file and import it again, on this server or
  another.
- A read-only API with personal tokens ([docs/api.md](docs/api.md)).
- Import trips from Tabidachi 1.x, with a report of anything that did not
  fit ([docs/moving-from-v1.md](docs/moving-from-v1.md)).

**Privacy and security**
- Accounts by invite only, passwords hashed with Argon2id.
- A strict content security policy: every script, style, photo and map
  tile is served from your own server.
- The only outside services are place search, cover photos and map tiles
  (OpenStreetMap, Wikipedia, Wikidata and Wikimedia Commons by default, each one
  replaceable or switched off) and the agents you add. The deploy guide
  lists exactly what each one is sent.

## Get started

You need two containers, Tabidachi and Postgres 17. The example in
[`deploy/`](deploy/) runs behind Traefik with https on your own domain;
other reverse proxies work too.

```sh
cp .env.example .env        # domain, folders, database password, secret key
docker compose up -d
docker compose exec tabidachi-app tabidachi create-admin you@example.com
docker compose exec -T tabidachi-app tabidachi set-password you@example.com
```

Sign in, then invite the others under People. The
[deploy guide](deploy/README.md) has every setting, what leaves the
server, upgrades and backups.

## Documentation

| | |
|---|---|
| [Deploy guide](deploy/README.md) | Install, configuration, reverse proxy, upgrades, backups |
| [API](docs/api.md) | The read-only API and the trip file format |
| [Moving from 1.x](docs/moving-from-v1.md) | Bringing trips across from Tabidachi 1 |
| [CHANGELOG](CHANGELOG.md) | What changed in each release |
| [AGENTS.md](AGENTS.md) | The architecture and every design decision, with the reasons |
| [Demo trips](demo/README.md) | How the screenshots are made |

## Develop

Everything runs in Docker, so you don't need Rust installed.

```sh
make dev                                   # hot-reload server + Postgres on :8080
make dev-admin EMAIL=you@example.com       # the first account (in a second terminal)
make dev-password EMAIL=you@example.com    # its password (prompted)
make test                                  # all tests, Postgres integration included
make lint                                  # rustfmt, clippy -D warnings, cargo deny (as CI)
make screenshots                           # the pictures in this README, from demo/
```

It's Rust (axum, sqlx, askama) with htmx and Postgres 17. The design
reference is at `/design` on a running server.

## About the demo trips

The screenshots show two made-up trips from [`demo/`](demo/): eleven
nights through Tokyo, Hakone, Kyoto and Osaka, and a Hokkaido trip that is
still a brief. The agent in them is a stand-in with canned answers. The
hotels, sights and trains are real places, but every booking is invented.
Cover photos come from Wikimedia Commons under their own licenses, each
credited in the photo viewer, and maps are © OpenStreetMap contributors.

## License

[AGPL-3.0-or-later](LICENSE). If you run a modified Tabidachi for other
people, you have to offer them its source.

The built-in time zone boundaries come from timezone-boundary-builder,
OpenStreetMap data under the Open Database License; Settings, About
credits them, as it does the map data.

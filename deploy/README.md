# Deploying Tabidachi

The released image `ghcr.io/xblackbytesx/tabidachi` behind Traefik, with
Postgres 17. Tags: `X.Y.Z`, `X.Y`, `latest` (and `X` from 1.0 on).

Running Tabidachi 1.x? This is a rewrite that starts its version numbers
again at 0.1.0. From 0.1.0, `latest` is the new app, with its own
database: pin your v1 image to its release first, and read
[docs/moving-from-v1.md](../docs/moving-from-v1.md).

## Files

Copy `docker-compose.yml` and `.env.example` (as `.env`) from this folder
into your stack, and fill in `.env`.

```sh
mkdir -p $DOCKER_ROOT/tabidachi/database $DOCKER_ROOT/tabidachi/data
sudo chown 1000:1000 $DOCKER_ROOT/tabidachi/data   # or your PUID:PGID
```

Trips live in Postgres; cover pictures and the map tile cache live in
`data/` (mounted at `/data`, written as `PUID:PGID`, 1000 by default). The app runs with a read-only root
filesystem and refuses to start when `/data` is not writable.

## Configuration

| Variable | Required | Meaning |
|---|---|---|
| `POSTGRES_PASSWORD` | yes | The database password. The compose file builds `DATABASE_URL` from it, `POSTGRES_USER` and `POSTGRES_DB` (both `tabidachi` by default) |
| `DOMAIN`, `SUBDOMAIN`, `CERT_RESOLVER`, `DOCKER_ROOT` | yes | The host name (`SUBDOMAIN.DOMAIN`), your Traefik certificate resolver, and where the two folders live |
| `TABIDACHI_VERSION`, `PUID`, `PGID` | no | The release to run (default `latest`), and the user the app runs as (default 1000) |
| `TABIDACHI_SECRET_KEY` | yes | 32 random bytes, base64. Encrypts agent credentials and private trip values at rest |
| `TABIDACHI_PUBLIC_URL` | no | The address people use, for invite links. Default: the request's host |
| `TABIDACHI_BEHIND_PROXY` | no | `true` behind Traefik: login throttling uses the client address Traefik adds to `X-Forwarded-For`. Default off (the header is ignored) |
| `TABIDACHI_BIND` | no | Listen address, default `0.0.0.0:8080` |
| `TABIDACHI_COOKIE_SECURE` | no | `false` only for plain-http LAN use (default on) |
| `TABIDACHI_DATA_DIR` | no | Where pictures (covers, plan photos) are stored, default `/data` |
| `TABIDACHI_NOMINATIM_URL` | no | Place search. Default `https://nominatim.openstreetmap.org` (public, at most one search a second); your own Nominatim's address, or empty to turn place search off |
| `TABIDACHI_COVER_SEARCH` | no | `false` stops looking up photos (stops and plans get none, the picker only uploads, agents get no photo tool). Default on: Wikipedia's lead photo for the place, then Wikimedia Commons; a plan's photo from Wikidata or Wikipedia only |
| `TABIDACHI_PEXELS_KEY` | no | A Pexels API key adds Pexels as a cover source |
| `TABIDACHI_TILE_URL` | no | Map tiles for the stop and day maps. Default `https://tile.openstreetmap.org`; your own tile server's address, or empty to turn maps off |
| `TABIDACHI_OVERPASS_URL` | no | The agents' `places_near` tool. Default `https://overpass-api.de/api/interpreter`; your own Overpass, or empty to turn the tool off |
| `TABIDACHI_WIKIVOYAGE_URL` | no | The agents' `guide` tool. Default `https://en.wikivoyage.org/w/api.php`, or empty to turn it off |
| `TABIDACHI_SEARXNG_URL` | no | Your SearXNG (JSON output enabled) for the agents' `search` tool. Off unless set |
| `RUST_LOG` | no | Log level, default `info` |

Generate the secret once and keep a copy with your backups:

```sh
openssl rand -base64 32
```

Losing or changing it makes every sealed value unreadable.

What leaves the server: a place search sends the words you typed (and,
for a plan, the area of its stop) to Nominatim; a photo lookup sends a
stop's or place's name, a plan's title or the words a person or agent
searched for to Wikipedia and Wikimedia Commons (and Pexels with a key),
and a place's Wikidata id to Wikidata, then downloads the picture.
Lookups wait their turn in one queue, a second apart, so check
`docker logs tabidachi-app 2>&1 | grep -iE "wikipedia|wikimedia|wikidata|photo"`
when photos do not appear. A map fetches the tiles around its places (cached 30 days
in `data/tiles`). Nothing else about a trip, and nothing about people.

Agents (Settings, Agents) are each person's own: the server sends their
asks to the address they enter (an OpenAI-compatible endpoint or a Hermes
agent), so that address must be reachable from the container. A trip's
private values go only in the classes that agent may see. The tools an
agent calls run here and send: `places_near` a point and a category to
Overpass; `guide` a destination name to Wikivoyage; `search` the query to
your SearXNG; `read_page` fetches one public https page (port 443, private
addresses refused, no redirects, 1 MB). Tool calls holding a private value
are refused. Answers are cached a day in memory. An idea card's photo
comes from the cover lookup above.

## DNS and ports

- One host name, e.g. `tabidachi.example.com`, routed by Traefik to port 8080.
- The router has no middlewares of its own; add yours with a
  `traefik.http.routers.tabidachi-app-secure.middlewares=...` label (an
  http to https redirect usually lives on the entrypoint). **Leave
  compression off**: the server compresses its own
  pages, and Traefik v3 also compresses server-sent events, which stalls the
  live updates the agent panel uses.
- The server sets its own Content-Security-Policy; if `secure-headers` also
  sets one, the stricter combination applies and must still allow
  `script-src 'self'`, `style-src 'self'`, `img-src 'self'` and
  `connect-src 'self'`.
- Postgres stays on the internal network.

## First run

```sh
docker compose up -d
docker compose exec tabidachi-app tabidachi create-admin you@example.com
docker compose exec -T tabidachi-app tabidachi set-password you@example.com
```

`set-password` reads one line from stdin. There is no open registration and
no login from environment variables: this CLI is the only way to the first
admin. Then sign in and invite people under People.

## Verification

```sh
docker compose ps                                    # both containers healthy
curl -fsS https://tabidachi.example.com/healthz      # ok
docker logs tabidachi-app 2>&1 | tail -20
```

Then sign in, open Settings (theme, time zone) and, as admin, People
(create an invite link, open it in a private window, create the account).

## Upgrades

Migrations run at start. Pin `TABIDACHI_VERSION` to a release, pull, restart.

## Backups

Back up the Postgres database and `data/`, and keep `TABIDACHI_SECRET_KEY`
with them.

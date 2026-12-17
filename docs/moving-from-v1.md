# Moving from Tabidachi 1.x

Tabidachi from 0.1.0 on is a rewrite with its own database and its own
version numbers (1.x was the first app; the rewrite starts at 0.1.0).
Nothing is upgraded in place: you run it beside your 1.x install, bring
each trip across as its v1 export file, and switch 1.x off when you are
satisfied.

## Before you start

- **Pin v1's image.** Both versions publish `ghcr.io/xblackbytesx/tabidachi`.
  From 0.1.0 on, `latest` is the new Tabidachi. If your v1 compose file says
  `:latest` (or no tag), change it to your v1 release (for example
  `:1.9.1`) before you pull anything.
- **Give it a new, empty database.** Both versions use Postgres 17 and a
  `DATABASE_URL`, but the schemas are unrelated. Pointed at v1's database,
  the new Tabidachi stops at its first migration (`relation "users" already
  exists`), changes nothing and does not start. The compose file in
  `deploy/` brings its own Postgres.
- **Generate `TABIDACHI_SECRET_KEY`** (`openssl rand -base64 32`)
  and keep it with your backups. v1 had no equivalent; it encrypts every
  private value, agent key and import file.

Then follow [deploy/README.md](../deploy/README.md): first admin from the
CLI, then invite the others under People.

## Moving a trip

1. In Tabidachi 1, open the trip and choose **Export**. You get one JSON
   file.
2. In the new Tabidachi, choose **Import a trip** on the trips list and pick
   the file (or paste its text).
3. Read the preview and the report beside it. Nothing is saved yet.
4. Tick what the report lists under **These look private** (booking
   codes, flight numbers, phone numbers found in notes) to move them into
   private fields, then **Import**.

The file is kept, sealed, with the trip until you delete the trip, so
the report can be read again later. Importing the same v1 file again
makes a second trip; delete the one you do not want. (Its own
files carry the trip's id, so re-importing one of those asks whether to
make a copy or replace the trip.)

To check files without a running server:
`tabidachi import-v1 --check trip.json` prints counts and report kinds
only, never values.

## What comes across

| Tabidachi 1.x | Tabidachi |
|---|---|
| Legs | Stops, with nights from their dates and the trip's time zone |
| Accommodation | The stop's stay: check-in and check-out, booked or not; the booking reference and address become private values |
| Days, day types, day notes | Days; the type becomes the day's label |
| Activities | Plans with a place built from location and coordinates; "dinner" and the like become meals |
| Transit | Journeys with one leg; flight numbers become private values |
| Accommodation events | Folded into the stay, not repeated |
| Selected day option | Its events become plans |
| Other day options | A block in the day's notes; Tabidachi offers once to turn them into idea cards |
| Phrasebooks | The trip's phrasebook, on the trip page, share links and paper |

**Partial, never silent.** Anything that does not parse (a date like
"late March", a coordinate that is not a number, an unknown type) stays as
text in the nearest notes and is a line in the report. Only a file that is
not a v1 export at all is refused.

## What does not come across

- **Pictures.** v1 cover and event images are not copied. After the
  import, every stop looks its cover up again in the background
  (Wikipedia, Wikimedia Commons, Pexels with a key), and activities at a
  known place get that place's photo; upload or pick your own with
  **Change the photo** (or **Add a photo**) on the stop or in the plan's
  sheet. The report counts
  what was left behind.
- **Flight tracking** (`trackFlight`): counted in the report, dropped.
- **Accounts, share links and API tokens.** People get an invite from the new server;
  make new share links and tokens there. Share links now choose which
  private classes they show (none by default); v1's showed flight numbers
  and hid booking references.
- **v1 settings and its AI prompt text.** Tabidachi has its own agent
  desk instead: bring an agent under Settings, Agents.

## Checking the result

- Days and dates match v1, and each stop has the right number of nights.
- Times sit in the stop's time zone; journeys that arrive the next day
  show `+1`.
- Private values show as labels with a lock on the trip page; in a plan's
  or stay's sheet they are masked until you press the eye.
- **Download** on the trip writes Tabidachi's own file; that, not the v1
  export, is your backup from now on.

## Switching v1 off

When every trip is across and checked, stop v1 and keep its database
backup and export files for as long as you like. Tabidachi never reads
v1's database.

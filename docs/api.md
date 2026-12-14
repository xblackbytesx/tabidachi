# Tabidachi API, version 1

Read-only access to your trips for your own scripts and apps. Every route
is a `GET`; there is no way to change a trip through the API.

## Tokens

Make one in **Settings, API tokens**. A token has a name and the private
classes it may read (none by default). It is shown once; Tabidachi keeps
only its SHA-256. Revoking it stops it at once.

```
Authorization: Bearer tbt_…
```

Cookies do not open the API, and the API never sets one.

## Routes

| Route | Answers |
| --- | --- |
| `GET /api/v1/trips` | `{"trips": [{"id", "title", "start_date", "nights", "stops"}]}` |
| `GET /api/v1/trips/{id}` | the trip document (below) |
| `GET /api/v1/images/{id}/{width}` | a cover as JPEG; `width` is 640, 1280 or 1920 |
| `GET /api/v1/share/{token}` | a shared trip as a document; the `tbv_` link token is the credential, no bearer token |

Errors are JSON, `{"error": "…"}`, with the usual status: 401 (with
`WWW-Authenticate: Bearer`), 404, 405 for anything but `GET`, 429 over
the rate limit (per address, per minute; share views count too).
Someone else's trip is a 404, the same as one that does not exist.

## The trip document

The same JSON that **Download** on a trip saves, and that **Import a
trip** reads back:

```json
{
  "format": "tabidachi-trip",
  "version": 2,
  "id": "…",
  "title": "Kansai in spring",
  "start_date": "2027-04-01",
  "stops": [
    {
      "id": "…", "name": "Kyoto", "place": "…", "nights": 3, "tz": "Asia/Tokyo",
      "stay": { "name": "Hotel Kanra Kyoto", "check_in": "15:00:00", "check_out": "11:00:00", "booking": {…} },
      "cover": { "image": "…", "source": "wikimedia", "source_url": "…", "author": "…", "license": "…" },
      "days": [ { "label": "Arrival", "notes": "", "items": [ … ] } ]
    }
  ],
  "home": { "label": "", "notes": "", "items": [ … ] },
  "places": [ { "id": "…", "name": "…", "lat": 34.9671, "lon": 135.7727, … } ],
  "phrasebooks": [ { "language": "Japanese", "phrases": [ … ] } ],
  "private_included": true,
  "private": [ { "owner": { "kind": "item", "id": "…" }, "class": "flight_numbers", "label": "Flight number", "value": "KL867" } ]
}
```

- **Stops** are in route order; each has one day per night, in order.
  `home` is the last day, the way home.
- **Items** are a day's plans in display order: `kind` (`activity`,
  `meal`, `transit`, `note`), `title`, local `start` and `end`,
  `duration_min`, `place` (an id in `places`), `notes`, `url`,
  `optional`, `booking`, and `legs` for transit (mode, carrier, each end's
  name, code, time, `day_offset`).
- **Times** are local civil times in the stop's zone; a transit leg
  carries its own.
- **Private values** appear only in the classes the token (or share
  link) names; `private_included` is false when it names none. Classes:
  `booking_refs`, `flight_numbers`, `travelers`, `stay_addresses`,
  `contacts`, `money`, `private_notes`.
- **Covers** carry their credit and `image`, the id for
  `/api/v1/images/{image}/{width}` (or `/s/{token}/images/{image}/{width}`
  for a shared trip). Picture bytes are never in the document.
- Unknown fields are refused on import, so a file stays exactly this
  shape. `version` goes up when the shape changes.

## Example

```sh
curl -H "Authorization: Bearer $TABIDACHI_TOKEN" https://trips.example.org/api/v1/trips
curl -H "Authorization: Bearer $TABIDACHI_TOKEN" https://trips.example.org/api/v1/trips/$ID > trip.json
```

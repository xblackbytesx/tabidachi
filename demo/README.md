# Demo trips

The README's pictures are made from this folder by `make screenshots`.

| File | What it is |
| --- | --- |
| `japan-in-spring.json` | The main demo: 11 nights through Tokyo, Hakone, Kyoto and Osaka in cherry blossom season, with stays, trains, flights, places, a Japanese phrasebook and a few private values (all made up, marked DEMO). A trip file in the import format ([docs/api.md](../docs/api.md)). |
| `hokkaido-in-winter.json` | A second trip that is still a brief: dates, who, must and nice to see, a fixed festival. Its Wishlist fills from the agent. |
| `agent.py` | A canned agent that speaks enough of the Hermes API to answer the two asks the script sends (ideas and a change for Kyoto, Wishlist ideas for Hokkaido), so no model is needed. Python's standard library only. |
| `screenshots.py` | Seeds a fresh server through its own pages (agent, imports, cover photos, the two asks, a sorted Wishlist), takes the shots into `docs/screenshots/`, and draws the hero. |
| `hero.html` | The laptop and phone the hero is drawn with. |

`make screenshots` runs all of it in containers
(`docker/docker-compose-screenshots.yml`) and throws the server away after.
The server needs the internet: cover photos come from Wikipedia and
Wikimedia Commons (each picture shows its credit) and maps from
OpenStreetMap. `out/` holds the run's state and is git-ignored.

Either trip also works as something to click through: on the trips list,
choose **Import a trip** and pick the file.

"""Seed a tabidachi server with the demo trip and take the README's pictures.

  seed    sign in, add the demo agent, import the two demo trips, find the
          stops' cover photos, and ask the agent two things: ideas and a
          change for Kyoto, and ideas for the Hokkaido trip's Wishlist
  shoot   the screenshots -> docs/screenshots/
  hero    the laptop + phone picture -> docs/screenshots/hero.png
  all     seed, shoot and hero (the default)

Run by `make screenshots` (docker/docker-compose-screenshots.yml), which sets:
  TABIDACHI_URL       the server, e.g. http://tabidachi:8080
  TABIDACHI_AGENT     the demo agent (agent.py) as the server reaches it
  TABIDACHI_EMAIL     the demo account, made with create-admin and set-password
  TABIDACHI_PASSWORD  its password
Needs playwright. Covers come from Wikipedia and Commons and maps from
OpenStreetMap, so the server needs the internet; the pictures carry
their credits.
"""

import json
import os
import pathlib
import re
import sys
import time
import urllib.parse

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
SHOTS = HERE.parent / "docs" / "screenshots"
TRIP_FILE = HERE / "japan-in-spring.json"
URL = os.environ.get("TABIDACHI_URL", "http://localhost:8080").rstrip("/")
AGENT = os.environ.get("TABIDACHI_AGENT", "http://agent:8642").rstrip("/")
EMAIL = os.environ.get("TABIDACHI_EMAIL", "aiko@example.com")
PASSWORD = os.environ.get("TABIDACHI_PASSWORD", "correct horse battery")
WIDTH, HEIGHT = 1440, 900
# What each stop's cover photo should show: the search words.
COVERS = {"Tokyo": "Shinjuku", "Hakone": "Lake Ashi", "Kyoto": "Yasaka Pagoda", "Osaka": "Dotonbori"}
ASK_KYOTO = "Kyoto will be busy in blossom week. Anything quieter near us, and is the Fushimi day too long?"
ASK_WINTER = "Hokkaido with two kids in February: what should we not miss?"
WISH_SORT = [("Niseko Grand Hirafu", "Want"), ("Noboribetsu Jigokudani", "Want"),
             ("Nijo Market breakfast", "Want"), ("Otaru canal at night", "Want"),
             ("Asahiyama Zoo penguin walk", "Maybe"), ("Sapporo Teine", "Not for us")]
LAUNCH = ["--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--allow-file-access-from-files"]
STATE = HERE / "out" / "state.json"


def wait_for_server():
    import urllib.request
    for _ in range(120):
        try:
            with urllib.request.urlopen(URL + "/healthz", timeout=2) as r:
                if r.status == 200:
                    return
        except OSError:
            pass
        time.sleep(1)
    sys.exit(f"no server at {URL}")


def context(browser, width=WIDTH, height=HEIGHT, scheme="dark", mobile=False):
    ctx = browser.new_context(viewport={"width": width, "height": height}, device_scale_factor=1.5,
                              color_scheme=scheme, locale="en-US", timezone_id="Asia/Tokyo",
                              is_mobile=mobile, has_touch=mobile,
                              # Playwright's waits evaluate strings, which the strict CSP refuses.
                              bypass_csp=True)
    page = ctx.new_page()
    page.goto(URL + "/login")
    page.fill("input[name=email]", EMAIL)
    page.fill("input[name=password]", PASSWORD)
    page.click("button[type=submit]")
    page.wait_for_load_state("networkidle")
    return ctx, page


def post(ctx, path, form=None, multipart=None, tries=1, htmx=False):
    headers = {"Origin": URL, **({"HX-Request": "true"} if htmx else {})}
    for n in range(tries):
        r = ctx.request.post(URL + path, headers=headers, form=form, multipart=multipart, max_redirects=0)
        if r.status < 400:
            return r
        if n + 1 < tries:
            time.sleep(20)
    sys.exit(f"POST {path}: {r.status} {r.text()[:300]}")


def ask(page, words):
    page.locator("#desk textarea[name=words]").fill(words)
    page.locator("#desk form.ask-form button[type=submit]").click()
    # Done once the answer's ideas have their places and photos: that takes a while.
    page.locator("#desk").get_by_text(words, exact=True).first.wait_for(timeout=30000)
    page.wait_for_function("!document.querySelector('#desk .run-status[data-status=running]')", timeout=300000)
    page.wait_for_timeout(1000)


def import_trip(ctx, path):
    r = post(ctx, "/trips/import", multipart={"text": path.read_text(encoding="utf-8")})
    r = post(ctx, r.headers["location"], form={"x": "1"})
    return re.search(r"/trips/([0-9a-f-]{36})", r.headers["location"]).group(1)


def seed():
    with sync_playwright() as pw:
        browser = pw.chromium.launch(args=LAUNCH)
        ctx, page = context(browser)
        post(ctx, "/settings/agents", form={"name": "Hermes", "kind": "hermes", "base_url": AGENT, "key": "demo",
                                             "location": "local", "sees": "defaults"})
        trip = import_trip(ctx, HERE / "japan-in-spring.json")
        doc = ctx.request.get(f"{URL}/trips/{trip}/export").json()
        stops = {s["name"]: s["id"] for s in doc["stops"]}
        for name, q in COVERS.items():
            # The picker's first candidate for each stop. Wikimedia answers a
            # burst with 429: one search at a time, retried until it offers some.
            cover = f"/trips/{trip}/stops/{stops[name]}/cover"
            for n in range(4):
                found = re.search(r'name="pick" value="([0-9a-f]{32})"',
                                  post(ctx, f"{cover}/find", form={"q": q}, htmx=True).text())
                if found:
                    post(ctx, f"{cover}/pick", form={"pick": found.group(1)}, htmx=True, tries=3)
                    break
                time.sleep(20)
            else:
                sys.exit(f"no photo found for {name}")
            time.sleep(3)
        winter = import_trip(ctx, HERE / "hokkaido-in-winter.json")

        page.goto(f"{URL}/trips/{trip}?view=days&ask=stop&on={stops['Kyoto']}")
        ask(page, ASK_KYOTO)
        page.goto(f"{URL}/trips/{winter}?view=wishlist&ask=trip")
        ask(page, ASK_WINTER)
        # Sort a few, the way a person would: wanted, one for maybe, one not for us.
        page.goto(f"{URL}/trips/{winter}?view=wishlist")
        for title, button in WISH_SORT:
            card = page.locator("li", has_text=title).filter(has=page.get_by_role("button", name=button)).last
            card.get_by_role("button", name=button).click()
            page.wait_for_load_state("networkidle")
            page.wait_for_timeout(400)

        STATE.parent.mkdir(parents=True, exist_ok=True)
        STATE.write_text(json.dumps({"trip": trip, "stops": stops, "winter": winter}), encoding="utf-8")
        browser.close()


def scroll_to(page, selector, offset=24):
    """Scroll so the element's top sits `offset` px below the viewport's
    top. App pages scroll inside <main>; the Preview scrolls the window."""
    page.evaluate("""([sel, off]) => {
        const main = document.querySelector('main'), el = document.querySelector(sel);
        const box = main && main.scrollHeight > main.clientHeight ? main : document.scrollingElement;
        box.scrollTop += el.getBoundingClientRect().top - off;
    }""", [selector, offset])
    page.wait_for_timeout(800)


def settle(page):
    page.wait_for_load_state("networkidle")
    page.evaluate("document.fonts.ready")
    page.wait_for_timeout(600)


def shot(page, name):
    SHOTS.mkdir(parents=True, exist_ok=True)
    page.screenshot(path=SHOTS / f"{name}.png")
    print("wrote", SHOTS / f"{name}.png")


def shoot():
    st = json.loads(STATE.read_text(encoding="utf-8"))
    trip, winter, kyoto = st["trip"], st["winter"], st["stops"]["Kyoto"]
    errors = []
    with sync_playwright() as pw:
        browser = pw.chromium.launch(args=LAUNCH)
        ctx, page = context(browser)
        page.on("console", lambda m: m.type == "error" and errors.append(m.text))

        # The trip, with the agent's ideas for Kyoto waiting in the column.
        page.goto(f"{URL}/trips/{trip}?view=days&ask=stop&on={kyoto}")
        settle(page)
        shot(page, "trip")
        # Kyoto's Fushimi Inari day: the proposed change shows dashed in place.
        scroll_to(page, f"#stop-{kyoto} .day:nth-of-type(2)")
        shot(page, "proposal")

        page.goto(f"{URL}/trips/{trip}?view=route")
        settle(page)
        scroll_to(page, ".route-map", 120)
        shot(page, "route")

        page.goto(f"{URL}/trips/{winter}?view=wishlist")
        settle(page)
        scroll_to(page, "#wish-map", 24)
        shot(page, "wishlist")

        page.goto(f"{URL}/")
        settle(page)
        shot(page, "trips")

        # Preview in the light theme: the trip as it stands, nothing else.
        lctx, lpage = context(browser, scheme="light")
        lpage.goto(f"{URL}/trips/{trip}/preview")
        settle(lpage)
        scroll_to(lpage, f"#stop-{kyoto}", 0)
        shot(lpage, "preview-light")

        pctx, phone = context(browser, 390, 844, mobile=True)
        phone.goto(f"{URL}/trips/{trip}?view=days")
        settle(phone)
        scroll_to(phone, f"#stop-{kyoto}", 0)
        shot(phone, "phone-day")
        browser.close()
    if errors:
        sys.exit("console errors: " + "; ".join(errors))


def hero():
    params = {"laptop": (SHOTS / "trip.png").as_uri(), "phone": (SHOTS / "phone-day.png").as_uri()}
    page_url = (HERE / "hero.html").as_uri() + "?" + urllib.parse.urlencode(params)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(args=LAUNCH)
        page = browser.new_page(viewport={"width": 1700, "height": 1100}, device_scale_factor=1.25)
        page.goto(page_url)
        page.wait_for_function("document.body.dataset.ready === 'yes'")
        page.locator("#stage").screenshot(path=SHOTS / "hero.png", omit_background=True)
        browser.close()
    print("wrote", SHOTS / "hero.png")


def main():
    what = sys.argv[1] if len(sys.argv) > 1 else "all"
    if what in ("seed", "shoot", "all"):
        wait_for_server()
    if what in ("seed", "all"):
        seed()
    if what in ("shoot", "all"):
        shoot()
    if what in ("hero", "all"):
        hero()


if __name__ == "__main__":
    main()

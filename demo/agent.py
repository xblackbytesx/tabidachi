"""A canned agent for the README's pictures: speaks enough of the Hermes
API (capabilities, sessions, runs and their event stream) to answer the
two asks demo/screenshots.py sends, so no model is needed. Python's
standard library only.

  an ask that mentions "Kyoto"   ideas for the Kyoto stop and a proposal
                                 for its Fushimi Inari day
  an ask that mentions "Hokkaido" ideas for that trip's Wishlist, in groups
  anything else                  a short note

Usage: python agent.py [port]   (default 8642, listens on all interfaces)
"""

import json
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

KYOTO_NOTE = (
    "Cherry blossom week is Kyoto's busiest, so here are three quieter corners "
    "near where you already are, and an unhurried tea ceremony for the Fushimi "
    "Inari day: you will be up since dawn."
)
KYOTO = {
    "summary": "A slower afternoon after the dawn climb",
    "ideas": [
        {"stop": "s3", "title": "Philosopher's Path", "kind": "sight", "minutes": 90,
         "why": "A canal walk under the cherry trees between Ginkaku-ji and Nanzen-ji, calm before nine.",
         "tickets": "no", "place": "Philosopher's Path"},
        {"stop": "s3", "title": "Shoren-in", "kind": "sight", "minutes": 60,
         "why": "Moss, camphor trees and a tatami hall facing the garden, rarely crowded.",
         "tickets": "advised", "place": "Shoren-in"},
        {"stop": "s3", "title": "Demachi Masugata market", "kind": "food", "minutes": 60,
         "why": "Mame-mochi from Futaba, the queue moves fast, then the Kamo river delta.",
         "tickets": "no", "place": "Demachi Masugata Shopping Street"},
    ],
    "changes": [
        {"op": "add_plan", "day": "d7", "kind": "activity", "title": "Tea ceremony in Gion",
         "start": "15:00", "duration_min": 60, "place": "Gion",
         "notes": "A small tea house; book a day ahead. Matcha and a seasonal sweet."},
        {"op": "set_day", "day": "d7", "label": "Torii at dawn, tea in the afternoon"},
    ],
}
WISH_NOTE = (
    "Hokkaido in February is all about the snow, so I grouped these: pick a ski day, "
    "an onsen night and a food stop or two, and let the route follow."
)
WISH = {
    "summary": "Hokkaido in the snow",
    "ideas": [
        {"title": "Niseko Grand Hirafu", "kind": "activity", "minutes": 360, "group": "A ski day",
         "why": "Famous powder and a ski school that teaches in English; the kids can start on the green runs."},
        {"title": "Sapporo Teine", "kind": "activity", "minutes": 300, "group": "A ski day",
         "why": "Forty minutes from Sapporo, views over the bay, no extra hotel move needed."},
        {"title": "Noboribetsu Jigokudani", "kind": "sight", "minutes": 120, "group": "An onsen night",
         "why": "Hell Valley steaming in the snow, then a ryokan with sulphur baths."},
        {"title": "Jozankei Onsen", "kind": "sight", "minutes": 180, "group": "An onsen night",
         "why": "An hour from Sapporo: an easy night after the festival crowds."},
        {"title": "Otaru canal at night", "kind": "sight", "minutes": 120,
         "why": "Gas lamps and snow lanterns along the old warehouses; also glassworks for the kids."},
        {"title": "Nijo Market breakfast", "kind": "food", "minutes": 60, "group": "Sapporo by food",
         "why": "Kaisendon with crab and sea urchin, early before the queues."},
        {"title": "Miso ramen in Ramen Yokocho", "kind": "food", "minutes": 45, "group": "Sapporo by food",
         "why": "Sapporo's own ramen, a warm stop after the ice sculptures."},
        {"title": "Asahiyama Zoo penguin walk", "kind": "day_trip", "minutes": 300,
         "why": "The penguins parade through the snow twice a day; an hour and a half by train.",
         "tickets": "no"},
    ],
}

RUNS = {}
LOCK = threading.Lock()


def frame(ev, seq, **data):
    data.update({"event": ev, "seq": seq})
    return f"event: {ev}\nid: {seq}\ndata: {json.dumps(data)}\n\n".encode()


class Agent(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def send_json(self, code, obj):
        body = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        p = self.path
        if p == "/v1/capabilities":
            return self.send_json(200, {"model": "demo", "auth": {"required": True}, "features": {
                "run_submission": True, "run_events_sse": True, "run_stop": True, "session_resources": True}})
        if p.startswith("/v1/runs/") and p.endswith("/events"):
            rid = p.split("/")[3]
            kind = rid.split("-")[0]
            note, block = {"kyoto": (KYOTO_NOTE, KYOTO), "wish": (WISH_NOTE, WISH)}.get(kind, ("Noted.", None))
            text = note + ("\n```tabidachi\n" + json.dumps(block) + "\n```" if block else "")
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Connection", "close")
            self.end_headers()
            try:
                self.wfile.write(frame("message.delta", 1, delta=text))
                self.wfile.write(frame("run.completed", 2, output=text))
                self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                pass
            with LOCK:
                RUNS[rid] = "completed"
            return
        if p.startswith("/v1/runs/"):
            with LOCK:
                status = RUNS.get(p.split("/")[3])
            if status is None:
                return self.send_json(404, {"error": {"message": "Run not found", "code": "run_not_found"}})
            return self.send_json(200, {"object": "hermes.run", "run_id": p.split("/")[3], "status": status})
        self.send_json(404, {})

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n).decode("utf-8", "replace") if n else ""
        if self.path == "/api/sessions":
            return self.send_json(201, {"session": {"id": "demo"}})
        if self.path == "/v1/runs":
            # The ask's own words follow "The traveler asks:"; the trip context before them names every stop.
            asked = body.rsplit("The traveler asks:", 1)[-1]
            kind = "kyoto" if "Kyoto" in asked else "wish" if "Hokkaido" in asked else "note"
            with LOCK:
                rid = f"{kind}-{len(RUNS)}"
                RUNS[rid] = "running"
            return self.send_json(202, {"run_id": rid, "status": "queued"})
        if self.path.endswith("/stop"):
            rid = self.path.split("/")[3]
            with LOCK:
                RUNS[rid] = "cancelled"
            return self.send_json(200, {"run_id": rid, "status": "stopping"})
        self.send_json(404, {})


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8642
    ThreadingHTTPServer(("0.0.0.0", port), Agent).serve_forever()

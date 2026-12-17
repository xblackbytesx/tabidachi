// Tabidachi: the few client-side bits HTMX does not cover. No inline
// handlers (the CSP forbids them): everything hangs off data- attributes,
// delegated from document so swapped-in content works too.
(function () {
  "use strict";

  // Accents travel as data-accent="#rrggbb" (a stop's color, from its cover
  // photo). The CSP forbids inline styles in markup, so they are applied
  // here through the CSSOM, which the CSP allows.
  var HEX = /^#[0-9a-f]{6}$/i;
  function applyAccents(root) {
    var els = root.querySelectorAll("[data-accent]");
    for (var i = 0; i < els.length; i++) {
      var v = els[i].getAttribute("data-accent");
      if (!HEX.test(v)) continue;
      els[i].style.setProperty("--accent-source", v);
      els[i].style.setProperty("--on-accent", onAccent(v));
    }
  }
  // White on the accent while it reaches 3:1 (bold numerals), else black:
  // the same rule as the map markers (maps.rs ink_on).
  function onAccent(hex) {
    var l = 0;
    var w = [0.2126, 0.7152, 0.0722];
    for (var k = 0; k < 3; k++) {
      var c = parseInt(hex.substr(1 + 2 * k, 2), 16) / 255;
      l += w[k] * (c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4));
    }
    return 1.05 / (l + 0.05) >= 3 ? "#ffffff" : "#000000";
  }
  document.addEventListener("DOMContentLoaded", function () { applyAccents(document); });
  document.addEventListener("htmx:load", function (e) { applyAccents(e.target); });

  // <button data-copy="#selector">: copy that element's text.
  document.addEventListener("click", function (e) {
    var btn = e.target.closest("[data-copy]");
    if (!btn) return;
    var src = document.querySelector(btn.getAttribute("data-copy"));
    if (!src || !navigator.clipboard) return;
    navigator.clipboard.writeText(src.textContent.trim()).then(function () {
      var old = btn.textContent;
      btn.textContent = "Copied";
      setTimeout(function () { btn.textContent = old; }, 1200);
    });
  });

  // <form data-confirm="Question?">: ask before submitting. Capture phase:
  // the body is hx-boost, and HTMX's own submit listener sits on the form,
  // so a bubbling listener would run after HTMX had already sent it
  // (found in Converge). Stopping the event here stops both.
  document.addEventListener("submit", function (e) {
    var form = e.target;
    if (form.matches && form.matches("form[data-confirm]") && !window.confirm(form.getAttribute("data-confirm"))) {
      e.preventDefault();
      e.stopPropagation();
    }
  }, true);

  // A refused action's reason lands in #flash at the top of the page; the
  // form may be far below it (the password form on a phone), so bring it
  // into view.
  document.addEventListener("htmx:afterSwap", function (e) {
    if (e.target && e.target.id === "flash" && e.target.firstElementChild) {
      e.target.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  });

  // Clear the flash box when a new request starts, so old notices do not
  // linger; not for a request from the notice itself (its Undo button).
  document.addEventListener("htmx:beforeRequest", function (e) {
    var f = document.getElementById("flash");
    if (f && !f.contains(e.target)) f.innerHTML = "";
  });

  // <button data-print>: the print stylesheet does the rest.
  document.addEventListener("click", function (e) {
    var b = e.target.closest("[data-print]");
    if (!b) return;
    // Close the More menu it sits in, so the menu is not left open after.
    var menu = b.closest("[popover]");
    if (menu && menu.hidePopover) menu.hidePopover();
    window.print();
  });

  // Every request says which tab the trip shows, also from outside the
  // itinerary (the agent column): an answer re-renders that tab.
  document.addEventListener("htmx:configRequest", function (e) {
    var it = document.getElementById("itinerary");
    if (it && !e.detail.headers["tabidachi-tab"]) e.detail.headers["tabidachi-tab"] = it.getAttribute("data-tab");
  });

  // The head's More is a popover (AGENTS.md, "Calm trip view plan"). CSS
  // anchors place it under its button; without them, place it here, and
  // close it on scroll, as it would no longer sit under the button.
  var anchors = window.CSS && CSS.supports && CSS.supports("anchor-name: --a");
  var placed = null;
  document.addEventListener("toggle", function (e) {
    var pop = e.target;
    if (anchors || !pop.matches || !pop.matches(".trip-menu")) return;
    if (e.newState !== "open") { placed = null; return; }
    var btn = document.querySelector("[popovertarget='" + pop.id + "']");
    if (!btn) return;
    var r = btn.getBoundingClientRect();
    var w = pop.offsetWidth;
    var gap = 8;
    var left = Math.min(Math.max(gap, r.right - w), window.innerWidth - w - gap);
    pop.style.left = Math.max(gap, left) + "px";
    pop.style.top = (r.bottom + 4) + "px";
    placed = pop;
  }, true);
  window.addEventListener("scroll", function () {
    if (placed && placed.hidePopover) placed.hidePopover();
  }, true);

  // The floating "proposed changes" button (below 72rem): open the agent
  // column's overlay, which holds "Waiting for you".
  document.addEventListener("click", function (e) {
    var b = e.target.closest("[data-open-desk]");
    if (!b) return;
    var desk = document.querySelector("#desk .desk");
    if (!desk) return;
    e.preventDefault();
    desk.removeAttribute("data-resting");
    desk.scrollTop = 0;
  });

  // A decided card folds to its stub, or opens again on Undo: ease the
  // height from the old to the new instead of jumping (AGENTS.md, "Calm
  // trip view plan").
  var calm = !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  var folding = null;
  document.addEventListener("htmx:beforeSwap", function (e) {
    var t = e.detail.target;
    folding = calm && t && t.id && t.hasAttribute && t.hasAttribute("data-smooth")
      ? { id: t.id, h: t.getBoundingClientRect().height } : null;
  });
  document.addEventListener("htmx:afterSettle", function () {
    if (!folding) return;
    var f = folding;
    folding = null;
    var el = document.getElementById(f.id);
    if (!el) return;
    var to = el.getBoundingClientRect().height;
    if (Math.abs(to - f.h) < 2) return;
    el.style.overflow = "hidden";
    el.style.blockSize = f.h + "px";
    el.getBoundingClientRect();
    el.style.transition = "block-size 220ms cubic-bezier(0.2, 0, 0, 1)";
    el.style.blockSize = to + "px";
    var done = function () {
      el.style.removeProperty("block-size");
      el.style.removeProperty("overflow");
      el.style.removeProperty("transition");
    };
    el.addEventListener("transitionend", done, { once: true });
    setTimeout(done, 400);
  });

  // Paper is light: print in the light theme whatever the screen uses, by
  // either button or the browser's own Print, then put the theme back.
  var screenTheme = null;
  // Phrasebooks are folded on screen and open on paper; the ones the
  // reader had folded are folded again afterwards.
  var foldedForPrint = [];
  window.addEventListener("beforeprint", function () {
    screenTheme = document.documentElement.getAttribute("data-theme");
    document.documentElement.setAttribute("data-theme", "light");
    foldedForPrint = Array.prototype.filter.call(document.querySelectorAll("details.phrasebook"), function (d) {
      return !d.open;
    });
    foldedForPrint.forEach(function (d) { d.open = true; });
  });
  window.addEventListener("afterprint", function () {
    if (screenTheme === null) document.documentElement.removeAttribute("data-theme");
    else document.documentElement.setAttribute("data-theme", screenTheme);
    foldedForPrint.forEach(function (d) { d.open = false; });
    foldedForPrint = [];
  });

  // The sheet's close link works without script (it reloads the trip);
  // with script it just empties the sheet.
  function closeSheet() {
    var host = document.getElementById("sheet");
    if (host && host.firstElementChild) {
      host.innerHTML = "";
      return true;
    }
    return false;
  }
  document.addEventListener("click", function (e) {
    var a = e.target.closest("[data-close-sheet]");
    if (a && closeSheet()) e.preventDefault();
    // The agent panel as an overlay (below 72rem): put it to rest.
    var d = e.target.closest("[data-close-desk]");
    var desk = d && d.closest(".desk");
    if (desk) {
      desk.setAttribute("data-resting", "");
      e.preventDefault();
    }
  });

  // In-place editors are <details class="edit">: one open at a time, the
  // first field focused, Escape closes (the innermost first).
  document.addEventListener("toggle", function (e) {
    var d = e.target;
    if (!d.matches || !d.matches("details.edit") || !d.open) return;
    var open = document.querySelectorAll("details.edit[open]");
    for (var i = 0; i < open.length; i++) if (open[i] !== d && !open[i].contains(d)) open[i].open = false;
    var field = d.querySelector("input:not([type=hidden]), textarea, select");
    if (field) field.focus();
  }, true);
  document.addEventListener("keydown", function (e) {
    if (e.key !== "Escape") return;
    var open = document.querySelectorAll("details.edit[open]");
    if (open.length) {
      var d = open[open.length - 1];
      d.open = false;
      var s = d.querySelector("summary");
      if (s) s.focus();
      return;
    }
    if (closeSheet()) return;
    // Below 72rem the agent panel is an overlay too.
    var desk = document.querySelector("#desk .desk:not([data-resting])");
    if (desk && window.matchMedia("(max-width: 71.99rem)").matches) desk.setAttribute("data-resting", "");
  });

  // Dragging a plan, or an idea from a stop's board, onto a day (a
  // computer with a mouse; the Move menu and "Put on" are the keyboard and
  // touch path). The drop posts what the menu does, with the plan it lands
  // after.
  var dragged = null;
  document.addEventListener("dragstart", function (e) {
    var item = e.target.closest && e.target.closest("[data-item], [data-idea]");
    if (!item) return;
    dragged = item;
    item.setAttribute("data-dragging", "");
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", item.getAttribute("data-item") || item.getAttribute("data-idea"));
  });
  document.addEventListener("dragend", function () {
    if (dragged) dragged.removeAttribute("data-dragging");
    dragged = null;
    var on = document.querySelectorAll("[data-drop]");
    for (var i = 0; i < on.length; i++) on[i].removeAttribute("data-drop");
  });
  function dayAt(e) {
    return dragged && e.target.closest ? e.target.closest("[data-day]") : null;
  }
  document.addEventListener("dragover", function (e) {
    var day = dayAt(e);
    if (!day) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
    var on = document.querySelectorAll("[data-drop]");
    for (var i = 0; i < on.length; i++) if (on[i] !== day) on[i].removeAttribute("data-drop");
    day.setAttribute("data-drop", "on");
  });
  document.addEventListener("drop", function (e) {
    var day = dayAt(e);
    if (!day) return;
    e.preventDefault();
    // After the last plan whose middle is above the pointer.
    var after = "";
    var items = day.querySelectorAll("[data-item]");
    for (var i = 0; i < items.length; i++) {
      if (items[i] === dragged) continue;
      var r = items[i].getBoundingClientRect();
      if (r.top + r.height / 2 < e.clientY) after = items[i].getAttribute("data-item");
    }
    var trip = day.closest("[data-trip]").getAttribute("data-trip");
    var idea = dragged.getAttribute("data-idea");
    var id = idea || dragged.getAttribute("data-item");
    var to = idea ? "/trips/" + trip + "/ideas/" + id + "/place" : "/trips/" + trip + "/items/" + id + "/move";
    // An idea from the agent column: it answers with its stub there, and
    // the itinerary out of band.
    var fromDesk = idea && dragged.closest("#desk");
    window.htmx.ajax("POST", fromDesk ? to + "?from=desk" : to, {
      target: fromDesk ? dragged : "#itinerary",
      swap: "outerHTML",
      values: { day: day.getAttribute("data-day"), after: after }
    });
  });

  // The agent panel. A preset fills the ask box (it stays editable).
  document.addEventListener("click", function (e) {
    var b = e.target.closest("[data-fill]");
    if (!b) return;
    var box = document.getElementById(b.getAttribute("data-fill"));
    if (!box) return;
    box.value = b.getAttribute("data-text");
    box.focus();
  });

  // A run in progress: follow its events (rendered HTML from the server),
  // then fetch the panel and the itinerary again, which show its ideas
  // and changes. One connection per run.
  var following = {};
  function follow(root) {
    var runs = (root.querySelectorAll ? root : document).querySelectorAll("[data-run-events]");
    Array.prototype.forEach.call(runs, function (el) {
      var url = el.getAttribute("data-run-events");
      if (following[url] || !window.EventSource) return;
      var es = new EventSource(url);
      following[url] = es;
      es.addEventListener("update", function (m) {
        var now = document.getElementById(el.id) || el;
        var t = document.createElement("template");
        t.innerHTML = m.data.trim();
        var fresh = t.content.firstElementChild;
        if (!fresh) return;
        now.innerHTML = fresh.innerHTML;
        if (window.htmx) window.htmx.process(now);
      });
      es.addEventListener("done", function () {
        es.close();
        delete following[url];
        var now = document.getElementById(el.id) || el;
        var panel = now.getAttribute("data-run-panel");
        if (!window.htmx) { window.location.reload(); return; }
        // The agent column again: the run's panel while it shows, else the
        // column at rest (its count and "Waiting for you").
        if (panel && document.querySelector("#desk .desk:not([data-resting])")) {
          window.htmx.ajax("GET", panel, { target: "#desk", swap: "outerHTML" });
        } else if (document.getElementById("desk")) {
          var tab = (document.getElementById("itinerary") || document.body).getAttribute("data-tab");
          var at = window.location.pathname + (tab ? "?view=" + tab : "");
          window.htmx.ajax("GET", at, { target: "#desk", select: "#desk", swap: "outerHTML" });
        }
        var trip = document.getElementById("itinerary");
        if (trip) window.htmx.ajax("GET", window.location.pathname, { target: "#itinerary", select: "#itinerary", swap: "outerHTML" });
      });
    });
  }
  document.addEventListener("DOMContentLoaded", function () { follow(document); });
  document.addEventListener("htmx:load", function (e) { follow(e.target); });

  // The photo viewer (AGENTS.md, "Photo viewer"): banners, the trip's
  // cover and plan photos open in one native dialog, stepping through
  // every photo on the page in order (the trip's cover is its first stop's,
  // so repeats are shown once). The credit stays hidden behind (i).
  var viewing = [];
  var at = 0;
  function photos() {
    var seen = {};
    var out = [];
    var els = document.querySelectorAll("#main [data-view]");
    for (var i = 0; i < els.length; i++) {
      var src = els[i].getAttribute("data-view");
      if (!src || seen[src]) continue;
      seen[src] = true;
      out.push(els[i]);
    }
    return out;
  }
  function show(n) {
    var box = document.getElementById("photo-viewer");
    if (!box || !viewing.length) return;
    at = (n + viewing.length) % viewing.length;
    var el = viewing[at];
    var base = el.getAttribute("data-view");
    var label = el.getAttribute("data-view-label") || "";
    var img = box.querySelector(".photo-viewer-image");
    img.src = base + "/1920";
    img.srcset = base + "/1280 1280w, " + base + "/1920 1920w";
    img.sizes = "100vw";
    img.alt = label ? "Photo of " + label : "Photo";
    box.querySelector(".photo-viewer-label").textContent = label;
    box.querySelector(".photo-viewer-count").textContent = viewing.length > 1 ? (at + 1) + " / " + viewing.length : "";
    var credit = el.getAttribute("data-view-credit") || "";
    var source = el.getAttribute("data-view-source") || "";
    var info = box.querySelector("[data-viewer=info]");
    var line = box.querySelector(".photo-viewer-credit");
    var link = box.querySelector(".photo-viewer-source");
    box.querySelector(".photo-viewer-credit-text").textContent = credit;
    if (/^https:\/\//.test(source)) { link.href = source; link.hidden = false; } else { link.removeAttribute("href"); link.hidden = true; }
    info.hidden = !credit && link.hidden;
    line.hidden = true;
    info.setAttribute("aria-expanded", "false");
    var navs = box.querySelectorAll(".photo-viewer-nav");
    for (var i = 0; i < navs.length; i++) navs[i].hidden = viewing.length < 2;
  }
  function openViewer(el) {
    var box = document.getElementById("photo-viewer");
    if (!box || typeof box.showModal !== "function") return;
    viewing = photos();
    var src = el.getAttribute("data-view");
    var n = 0;
    for (var i = 0; i < viewing.length; i++) if (viewing[i].getAttribute("data-view") === src) n = i;
    show(n);
    if (!box.open) box.showModal();
  }
  var INTERACTIVE = "a, button, form, input, select, textarea, label, summary, details, dialog";
  document.addEventListener("click", function (e) {
    var t = e.target;
    if (!t.closest) return;
    var box = t.closest("#photo-viewer");
    if (box) {
      var act = t.closest("[data-viewer]");
      var what = act && act.getAttribute("data-viewer");
      if (what === "close" || t === box) box.close();
      else if (what === "prev") show(at - 1);
      else if (what === "next") show(at + 1);
      else if (what === "info") {
        var line = box.querySelector(".photo-viewer-credit");
        line.hidden = !line.hidden;
        act.setAttribute("aria-expanded", line.hidden ? "false" : "true");
      }
      return;
    }
    var host = t.closest("[data-view]");
    if (!host) return;
    // A plan photo, or a banner's own button: open. A banner elsewhere:
    // only where nothing else takes the click, and not after selecting text.
    var direct = t.closest("button[data-view], [data-view-open]");
    if (!direct && (t.closest(INTERACTIVE) || String(window.getSelection && window.getSelection()).length)) return;
    e.preventDefault();
    openViewer(host);
  });
  document.addEventListener("keydown", function (e) {
    var box = document.getElementById("photo-viewer");
    if (!box || !box.open) return;
    if (e.key === "ArrowLeft") { show(at - 1); e.preventDefault(); }
    if (e.key === "ArrowRight") { show(at + 1); e.preventDefault(); }
  });
  var swipeX = null;
  document.addEventListener("touchstart", function (e) {
    swipeX = e.target.closest && e.target.closest("#photo-viewer") && e.touches.length === 1 ? e.touches[0].clientX : null;
  }, { passive: true });
  document.addEventListener("touchend", function (e) {
    if (swipeX === null || !e.changedTouches.length) return;
    var dx = e.changedTouches[0].clientX - swipeX;
    swipeX = null;
    if (Math.abs(dx) > 50 && viewing.length > 1) show(dx < 0 ? at + 1 : at - 1);
  });
})();

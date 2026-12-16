//! The trip pages through the real router: create, quick add, the sheet,
//! private values, moving, Undo, and other people's trips.

mod common;

use axum::http::StatusCode;
use common::{Db, get, post};
use tabidachi_server::auth::Role;
use tabidachi_server::users;

async fn signed_in(db: &Db, email: &str) -> String {
    users::create(&db.pool, email, Role::User).await.unwrap();
    users::set_password(&db.pool, email, "correct horse battery").await.unwrap();
    let a = post(&db.app(), "/login", &[("email", email), ("password", "correct horse battery")], None, false).await;
    a.session().expect("signed in")
}

/// The ids in `attr="prefix-<uuid>"` attributes, in page order.
fn ids(body: &str, prefix: &str) -> Vec<String> {
    body.match_indices(prefix).map(|(i, _)| body[i + prefix.len()..i + prefix.len() + 36].to_string()).collect()
}

async fn new_trip(db: &Db, s: &str) -> String {
    let app = db.app();
    let a = post(&app, "/trips", &[("place", "Kyoto"), ("nights", "2"), ("start", "2027-04-01")], Some(s), false).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER, "{}", a.body);
    a.location().unwrap().to_string()
}

#[tokio::test]
async fn plan_a_trip_by_hand() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let s = signed_in(&db, "ada@example.com").await;
    let url = new_trip(&db, &s).await;
    let page = get(&app, &url, Some(&s)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Thursday 1 April"), "dated days");
    assert!(page.body.contains("<h1 id=\"trip-title\">Kyoto</h1>"));
    let days = ids(&page.body, "id=\"day-");
    assert_eq!(days.len(), 3, "two nights and the way home");
    // The everyday actions in the head; download, print and delete in More.
    assert!(page.body.contains("trip-more") && page.body.contains("Delete trip"));
    // More is a popover, Title and dates a sheet: the head never grows
    // (AGENTS.md, "Calm trip view plan").
    assert!(page.body.contains("popovertarget=\"trip-menu-") && page.body.contains("class=\"trip-menu\""));
    assert!(!page.body.contains("<details class=\"edit trip-"), "no in-place editor in the head");

    // With a trip, the trips page leads with the trips; the start forms
    // wait in the New trip sheet (`?new=1`, which htmx fetches too).
    let home = get(&app, "/", Some(&s)).await.body;
    assert!(home.contains("New trip") && home.contains("Kyoto"));
    assert!(!home.contains("start-title"), "no start form on the page");
    let sheet = get(&app, "/?new=1", Some(&s)).await.body;
    assert!(sheet.contains("sheet-title") && sheet.contains("start-title") && sheet.contains("plan-title"));

    // Quick add, as HTMX: the itinerary comes back with the plan, and the
    // line keeps focus for the next one.
    let add = format!("{url}/days/{}/add", days[0]);
    let a = post(&app, &add, &[("line", "KL861 AMS 11:55 KIX 08:35+1")], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(a.body.starts_with("<div id=\"itinerary\""), "{}", &a.body[..a.body.len().min(300)]);
    assert!(a.body.contains("Flight AMS → KIX"));
    assert!(a.body.contains("AMS 11:55 → KIX 08:35 +1 · KL"));
    assert!(a.body.contains("autofocus"));
    // The flight number is private: masked chip only, never the number.
    assert!(a.body.contains("flight number"));
    assert!(!a.body.contains("KL861"), "the number is not on the page");
    let a = post(&app, &add, &[("line", "19:30 dinner in Pontocho")], Some(&s), true).await;
    let a2 = post(&app, &add, &[("line", "09:00 Fushimi Inari")], Some(&s), true).await;
    let order = ["Fushimi Inari", "Flight AMS", "dinner in Pontocho"];
    let pos: Vec<usize> = order.iter().map(|t| a2.body.find(t).unwrap()).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "timed plans in time order");
    assert_eq!(a.status, StatusCode::OK);
    let items = ids(&a2.body, "id=\"item-");
    assert_eq!(items.len(), 3);

    // The sheet, then saving it.
    let flight = &items[1];
    let sheet = get_htmx(&app, &format!("{url}/items/{flight}"), &s).await;
    assert!(sheet.contains("leg0_from_code") && sheet.contains("value=\"AMS\""), "transit fields");
    assert!(sheet.contains("•••• 1"), "masked in the sheet");
    let pid = ids(&sheet, "/private/")[0].clone();
    let shown = post(&app, &format!("{url}/private/{pid}/reveal"), &[], Some(&s), true).await;
    assert!(shown.body.contains("KL861"));
    assert_eq!(shown.headers.get("cache-control").unwrap(), "no-store");

    // Move the dinner to day 2 through the Move menu.
    let dinner = &items[2];
    let a =
        post(&app, &format!("{url}/items/{dinner}/move"), &[("day", &days[1]), ("after", "end")], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    let day2 = a.body.find(&format!("id=\"day-{}\"", days[1])).unwrap();
    assert!(a.body.find("dinner in Pontocho").unwrap() > day2);

    // Remove with Undo.
    let a = post(&app, &format!("{url}/items/{dinner}/remove"), &[], Some(&s), true).await;
    assert!(!a.body.contains("dinner in Pontocho</a>"));
    assert!(a.body.contains("Undo") && a.body.contains(&format!("/items/{dinner}/restore")));
    let a = post(&app, &format!("{url}/items/{dinner}/restore"), &[], Some(&s), true).await;
    assert!(a.body.contains("dinner in Pontocho"));

    // A second stop, a stay with a reference, and the check-in row.
    let a =
        post(&app, &format!("{url}/stops"), &[("name", "Osaka"), ("nights", "1"), ("after", "")], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    let stops = ids(&a.body, "class=\"stop\" id=\"stop-");
    assert_eq!(stops.len(), 2);
    let a = post(
        &app,
        &format!("{url}/stops/{}/stay", stops[1]),
        &[
            ("name", "Hotel Hanshin"),
            ("status", "booked"),
            ("provider", "Booking.com"),
            ("check_in", "15:00"),
            ("check_out", ""),
        ],
        Some(&s),
        true,
    )
    .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(a.body.contains("Check in at Hotel Hanshin"));
    db.drop().await;
}

async fn get_htmx(app: &axum::Router, path: &str, s: &str) -> String {
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt as _;
    use tower::ServiceExt as _;
    let req = Request::get(path)
        .header(header::HOST, "trips.test")
        .header(header::COOKIE, format!("tabidachi_session={s}"))
        .header("hx-request", "true")
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
}

#[tokio::test]
async fn without_script_every_form_redirects_back() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let s = signed_in(&db, "ada@example.com").await;
    let url = new_trip(&db, &s).await;
    let day = ids(&get(&app, &url, Some(&s)).await.body, "id=\"day-")[0].clone();
    let a = post(&app, &format!("{url}/days/{day}/add"), &[("line", "Gion at dusk")], Some(&s), false).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER);
    assert_eq!(a.location().unwrap(), format!("{url}#day-{day}"));
    let page = get(&app, &url, Some(&s)).await.body;
    let item = ids(&page, "id=\"item-")[0].clone();
    // The sheet opens as part of the page.
    let page = get(&app, &format!("{url}?item={item}"), Some(&s)).await.body;
    assert!(page.contains("class=\"sheet\""));
    // A refused edit explains itself on a page of its own.
    let a = post(&app, &format!("{url}/days/{day}/add"), &[("line", "  ")], Some(&s), false).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert!(a.body.contains("<html") && a.body.contains("Type a plan first"));
    db.drop().await;
}

#[tokio::test]
async fn trips_are_private_to_their_owner() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let ada = signed_in(&db, "ada@example.com").await;
    let mia = signed_in(&db, "mia@example.com").await;
    let url = new_trip(&db, &ada).await;
    assert_eq!(get(&app, &url, Some(&mia)).await.status, StatusCode::NOT_FOUND);
    let day = ids(&get(&app, &url, Some(&ada)).await.body, "id=\"day-")[0].clone();
    let a = post(&app, &format!("{url}/days/{day}/add"), &[("line", "sneaky")], Some(&mia), true).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);
    assert_eq!(post(&app, &format!("{url}/delete"), &[], Some(&mia), false).await.status, StatusCode::NOT_FOUND);
    assert!(!get(&app, "/", Some(&mia)).await.body.contains("class=\"trip-card\""));
    // The owner sees it listed, then deletes it.
    assert!(get(&app, "/", Some(&ada)).await.body.contains(&url));
    let a = post(&app, &format!("{url}/delete"), &[], Some(&ada), false).await;
    assert_eq!(a.location(), Some("/"));
    assert_eq!(get(&app, &url, Some(&ada)).await.status, StatusCode::NOT_FOUND);
    db.drop().await;
}

#[tokio::test]
async fn stale_and_refused_edits_say_why() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let s = signed_in(&db, "ada@example.com").await;
    let url = new_trip(&db, &s).await;
    let head = format!("{url}/head");
    // Title and dates opens in the sheet; without script, on the page.
    let sheet = get_htmx(&app, &head, &s).await;
    assert!(sheet.contains("<h2 id=\"sheet-title\">Title and dates</h2>") && sheet.contains("name=\"title\""));
    let a = get(&app, &head, Some(&s)).await;
    assert_eq!(a.headers.get("location").unwrap(), &format!("{url}?head=1"));
    let page = get(&app, &format!("{url}?head=1"), Some(&s)).await;
    assert!(page.body.contains("Title and dates</h2>"));
    let a = post(&app, &head, &[("title", "Kansai"), ("start", ""), ("v", "1")], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(a.body.contains("hx-swap-oob=\"outerHTML\"") && a.body.contains("Kansai"));
    assert!(a.body.contains("<div id=\"sheet\" hx-swap-oob=\"innerHTML\"></div>"), "saving closes the sheet");
    assert!(a.body.contains("dates open"));
    let a = post(&app, &head, &[("title", "Nippon"), ("start", ""), ("v", "1")], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert!(a.body.contains("another tab"));
    assert_eq!(a.headers.get("hx-retarget").unwrap(), "#flash");
    // Fewer nights would drop a day that has plans.
    let page = get(&app, &url, Some(&s)).await.body;
    let days = ids(&page, "id=\"day-");
    let stop = ids(&page, "class=\"stop\" id=\"stop-")[0].clone();
    post(&app, &format!("{url}/days/{}/add", days[1]), &[("line", "Nara")], Some(&s), true).await;
    let a =
        post(&app, &format!("{url}/stops/{stop}"), &[("name", "Kyoto"), ("nights", "1"), ("tz", "")], Some(&s), true)
            .await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert!(a.body.contains("still has 1 plan"), "{}", a.body);
    let a = post(
        &app,
        &format!("{url}/stops/{stop}"),
        &[("name", "Kyoto"), ("nights", "2"), ("tz", "Mars/Base")],
        Some(&s),
        true,
    )
    .await;
    assert!(a.body.contains("not a time zone"));
    db.drop().await;
}

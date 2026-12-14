//! Trips in and out through the real router: a v1 import with its preview
//! and report, the export file, re-importing it as a copy or in place, and
//! other people's imports and trips.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{Answer, Db, get, post, send};
use tabidachi_server::auth::Role;
use tabidachi_server::users;

const KANSAI: &str = include_str!("../../core/fixtures/v1/kansai.json");

async fn signed_in(db: &Db, email: &str) -> String {
    users::create(&db.pool, email, Role::User).await.unwrap();
    users::set_password(&db.pool, email, "correct horse battery").await.unwrap();
    let a = post(&db.app(), "/login", &[("email", email), ("password", "correct horse battery")], None, false).await;
    a.session().expect("signed in")
}

/// The import form: `field` is "file" or "text".
async fn upload(app: &axum::Router, session: &str, field: &str, body_text: &str) -> Answer {
    let b = "XtabidachiBoundary";
    let file = if field == "file" { "; filename=\"trip.json\"\r\nContent-Type: application/json" } else { "" };
    let body =
        format!("--{b}\r\nContent-Disposition: form-data; name=\"{field}\"{file}\r\n\r\n{body_text}\r\n--{b}--\r\n");
    let req = Request::post("/trips/import")
        .header(header::HOST, "trips.test")
        .header(header::ORIGIN, "http://trips.test")
        .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={b}"))
        .header(header::COOKIE, format!("tabidachi_session={session}"))
        .body(Body::from(body))
        .unwrap();
    send(app, req).await
}

async fn count(db: &Db, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string())).fetch_one(&db.pool).await.unwrap()
}

#[tokio::test]
async fn a_v1_trip_moves_in_and_out_again() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let s = signed_in(&db, "ada@example.com").await;

    // Upload: staged, then the preview. Nothing is a trip yet.
    let a = upload(&app, &s, "file", KANSAI).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER, "{}", a.body);
    let preview_url = a.location().unwrap().to_string();
    assert_eq!(count(&db, "SELECT count(*) FROM trips").await, 0);
    let p = get(&app, &preview_url, Some(&s)).await;
    assert_eq!(p.status, StatusCode::OK, "{}", p.body);
    assert!(p.body.contains("Kansai in spring"));
    assert!(p.body.contains("Tabidachi v1 export"));
    assert!(p.body.contains("Arrives before it leaves"), "report lines");
    assert!(p.body.contains("+81 6 6211 0000"), "the suggested value, to decide on");
    assert!(p.body.contains("Fushimi Inari"), "the itinerary preview");
    assert!(!p.body.contains("4021-338-1170"), "sealed values are masked in the preview");
    assert!(!p.body.contains("class=\"quick-add\""), "read-only");
    assert!(!p.body.contains("hx-get=\"/trips/"), "no sheets to open");
    // The file is sealed at rest.
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT sealed FROM imports").fetch_one(&db.pool).await.unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("Kansai"));

    // Someone else sees neither the preview nor its import.
    let eve = signed_in(&db, "eve@example.com").await;
    assert_eq!(get(&app, &preview_url, Some(&eve)).await.status, StatusCode::BAD_REQUEST);
    assert_ne!(post(&app, &preview_url, &[], Some(&eve), false).await.status, StatusCode::SEE_OTHER);

    // Import, moving the phone number into a private value.
    let a = post(&app, &preview_url, &[("move_0", "on")], Some(&s), false).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER, "{}", a.body);
    let trip_url = a.location().unwrap().to_string();
    let page = get(&app, &trip_url, Some(&s)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Kyoto") && page.body.contains("Osaka"));
    assert!(page.body.contains("Dinner in Dotonbori"));
    assert!(!page.body.contains("6211 0000"), "moved out of the notes");
    assert_eq!(count(&db, "SELECT count(*) FROM private_values").await, 6);
    assert_eq!(count(&db, "SELECT count(*) FROM extras").await, 1, "the phrasebook");
    assert_eq!(count(&db, "SELECT count(*) FROM places WHERE address <> ''").await, 1);
    assert_eq!(count(&db, "SELECT count(*) FROM places WHERE tz = 'Asia/Tokyo'").await, 5, "zones from coordinates");
    assert_eq!(count(&db, "SELECT count(*) FROM trip_changes WHERE actor = 'import'").await, 1);
    let journal: String = sqlx::query_scalar("SELECT ops::text FROM trip_changes").fetch_one(&db.pool).await.unwrap();
    assert!(!journal.contains("4021-338") && !journal.contains("KL867"), "the journal holds no private value");
    // The import is kept with its trip; its report no longer holds the
    // suggested values, and reads again.
    let report: String =
        sqlx::query_scalar("SELECT report::text FROM imports WHERE status = 'done'").fetch_one(&db.pool).await.unwrap();
    assert!(!report.contains("6211"));
    let again = get(&app, &preview_url, Some(&s)).await;
    assert!(again.body.contains("What came across") && again.body.contains("Open the trip"));
    assert!(get(&app, "/trips/import", Some(&s)).await.body.contains("Earlier imports"));

    // Export, with and without private values.
    let with = get(&app, &format!("{trip_url}/export?private=1"), Some(&s)).await;
    assert_eq!(with.status, StatusCode::OK);
    let cd = with.headers.get(header::CONTENT_DISPOSITION).unwrap().to_str().unwrap();
    assert_eq!(cd, "attachment; filename=\"kansai-in-spring-2027-04-01.json\"");
    assert!(with.body.contains("\"format\": \"tabidachi-trip\"") && with.body.contains("4021-338-1170"));
    let without = get(&app, &format!("{trip_url}/export"), Some(&s)).await;
    assert!(!without.body.contains("4021-338-1170") && without.body.contains("\"private_included\": false"));
    assert_eq!(get(&app, &format!("{trip_url}/export?private=1"), Some(&eve)).await.status, StatusCode::NOT_FOUND);

    // The file comes back in: you have this trip, so a copy by default.
    let a = upload(&app, &s, "text", &with.body).await;
    let url2 = a.location().unwrap().to_string();
    let p = get(&app, &url2, Some(&s)).await;
    assert!(p.body.contains("You already have this trip") && p.body.contains("Tabidachi trip file"), "{}", p.body);
    let a = post(&app, &url2, &[("as", "copy")], Some(&s), false).await;
    let copy_url = a.location().unwrap().to_string();
    assert_ne!(copy_url, trip_url);
    assert_eq!(count(&db, "SELECT count(*) FROM trips").await, 2);
    let copy = get(&app, &copy_url, Some(&s)).await;
    assert!(copy.body.contains("Fushimi Inari") && copy.body.contains("Dinner in Dotonbori"));
    assert_eq!(count(&db, "SELECT count(*) FROM private_values").await, 12, "the values came along");

    // Or in place: same trip, same id, its contents replaced.
    let a = upload(&app, &s, "text", &without.body).await;
    let url3 = a.location().unwrap().to_string();
    let a = post(&app, &url3, &[("as", "replace")], Some(&s), false).await;
    assert_eq!(a.location().unwrap(), trip_url);
    assert_eq!(count(&db, "SELECT count(*) FROM trips").await, 2);
    let replaced = get(&app, &trip_url, Some(&s)).await;
    assert!(replaced.body.contains("Fushimi Inari"));
    let trip_id = trip_url.trim_start_matches("/trips/");
    let left: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM private_values WHERE trip = '{trip_id}'"
    )))
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(left, 0, "replaced by a file without private values");

    // Deleting the trip takes its import along.
    let before = count(&db, "SELECT count(*) FROM imports").await;
    post(&app, &format!("{trip_url}/delete"), &[], Some(&s), false).await;
    assert!(count(&db, "SELECT count(*) FROM imports").await < before);
    db.drop().await;
}

#[tokio::test]
async fn what_is_not_a_trip_is_refused_and_kept_nowhere() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let s = signed_in(&db, "ada@example.com").await;
    let a = upload(&app, &s, "text", "{\"title\": \"no legs\"}").await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert!(a.body.contains("neither"), "{}", a.body);
    let a = upload(&app, &s, "text", "").await;
    assert!(a.body.contains("Choose a file"));
    assert_eq!(count(&db, "SELECT count(*) FROM imports").await, 0);

    // Cancel forgets a staged file.
    let a = upload(&app, &s, "text", KANSAI).await;
    let url = a.location().unwrap().to_string();
    let a = post(&app, &format!("{url}/cancel"), &[], Some(&s), false).await;
    assert_eq!(a.location(), Some("/trips/import"));
    assert_eq!(count(&db, "SELECT count(*) FROM imports").await, 0);

    // A preview left open goes when its day is up, without another import.
    upload(&app, &s, "text", KANSAI).await;
    assert_eq!(tabidachi_server::exchange::sweep(&db.pool).await.unwrap(), 0, "not yet");
    sqlx::query("UPDATE imports SET expires_at = now() - interval '1 second'").execute(&db.pool).await.unwrap();
    assert_eq!(tabidachi_server::exchange::sweep(&db.pool).await.unwrap(), 1);
    assert_eq!(count(&db, "SELECT count(*) FROM imports").await, 0);
    db.drop().await;
}

/// The link in a share sheet, as its path.
fn link_in(body: &str) -> String {
    let i = body.find("/s/tbv_").expect("a new link in the sheet");
    body[i..i + 3 + 4 + 43].to_string()
}

#[tokio::test]
async fn share_links_show_what_they_name_to_anyone_until_revoked() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let s = signed_in(&db, "ada@example.com").await;
    let a = upload(&app, &s, "file", KANSAI).await;
    let trip_url = post(&app, a.location().unwrap(), &[], Some(&s), false).await.location().unwrap().to_string();

    // A brief: planning material, never on a link.
    let a = post(
        &app,
        &format!("{trip_url}/brief"),
        &[("where", "Kansai"), ("notes", "Mira hates crowds")],
        Some(&s),
        true,
    )
    .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);

    // Two links: one showing booking references, one showing nothing.
    let a = post(&app, &format!("{trip_url}/share"), &[("name", "Mira"), ("class_booking_refs", "on")], Some(&s), true)
        .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(a.body.contains("shown this once"));
    let mira = link_in(&a.body);
    let a = post(&app, &format!("{trip_url}/share"), &[("name", "Neighbors"), ("expires", "7")], Some(&s), true).await;
    let plain = link_in(&a.body);
    assert!(!a.body.contains(&mira), "a token is shown once only");
    assert!(a.body.contains("Mira") && a.body.contains("booking reference"));
    assert_eq!(count(&db, "SELECT count(*) FROM trip_shares WHERE token_hash IS NOT NULL").await, 2);

    // Signed out, the link opens the trip read-only.
    let v = get(&app, &mira, None).await;
    assert_eq!(v.status, StatusCode::OK, "{}", v.body);
    assert_eq!(v.headers.get("x-robots-tag").unwrap(), "noindex, nofollow");
    assert_eq!(v.headers.get("referrer-policy").unwrap(), "no-referrer");
    assert!(v.body.contains("Kansai in spring") && v.body.contains("Fushimi Inari"));
    assert!(v.body.contains("4021-338-1170"), "its class, in the clear");
    assert!(!v.body.contains("KL867"), "flight numbers are not its class");
    assert!(v.body.contains("Phrasebook") && v.body.contains("konnichiwa"));
    assert!(!v.body.contains("hates crowds"), "no brief on a link");
    let token = mira.trim_start_matches("/s/");
    let doc = get(&app, &format!("/api/v1/share/{token}"), None).await;
    assert_eq!(doc.status, StatusCode::OK, "{}", doc.body);
    assert!(doc.body.contains("Fushimi Inari") && !doc.body.contains("hates crowds"), "no brief in the document");
    for edit in ["class=\"quick-add\"", "hx-post", "Delete trip", "/export", "side-nav"] {
        assert!(!v.body.contains(edit), "no {edit} on a shared trip");
    }
    let v = get(&app, &plain, None).await;
    assert!(!v.body.contains("4021-338-1170") && v.body.contains("booking reference •••• 1170"), "masked");

    // Pictures only through the trip's own covers.
    let stray = format!("{mira}/images/{}/640", uuid::Uuid::new_v4());
    assert_eq!(get(&app, &stray, None).await.status, StatusCode::NOT_FOUND);
    // The owner's routes stay closed to the link.
    assert_eq!(get(&app, &format!("{trip_url}/export"), None).await.status, StatusCode::SEE_OTHER);

    // Revoked, expired and made-up links are all simply not there.
    let sheet = get(&app, &format!("{trip_url}/share"), Some(&s)).await;
    let page = get(&app, &format!("{trip_url}?share=1"), Some(&s)).await;
    assert!(sheet.status == StatusCode::SEE_OTHER && page.body.contains("Make a link"));
    let ids: Vec<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM trip_shares WHERE name = 'Mira'").fetch_all(&db.pool).await.unwrap();
    let a = post(&app, &format!("{trip_url}/share/{}/revoke", ids[0]), &[], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK);
    assert!(!a.body.contains("<span class=\"row-title\">Mira</span>"), "gone from the list");
    assert_eq!(get(&app, &mira, None).await.status, StatusCode::NOT_FOUND);
    sqlx::query("UPDATE trip_shares SET expires_at = now() - interval '1 second'").execute(&db.pool).await.unwrap();
    assert_eq!(get(&app, &plain, None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, "/s/tbv_nope", None).await.status, StatusCode::NOT_FOUND);
    let eve = signed_in(&db, "eve@example.com").await;
    let a = post(&app, &format!("{trip_url}/share"), &[("name", "x")], Some(&eve), true).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);
    db.drop().await;
}

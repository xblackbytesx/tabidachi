//! The trip store against Postgres: round trips through the tables, the
//! single writer per trip, stale forms, sealed private values, Undo.

mod common;

use common::Db;
use jiff::civil::{Time, date};
use tabidachi_core::ops::{ItemPatch, Op};
use tabidachi_core::private::Class;
use tabidachi_core::trip::{Booking, BookingStatus, Endpoint, Kind, Leg, Mode, Stay};
use tabidachi_server::auth::Role;
use tabidachi_server::crypto::Secrets;
use tabidachi_server::trips::{self, Batch, ChangeError, Owner, PrivateWrite};
use tabidachi_server::users;
use uuid::Uuid;

fn secrets() -> Secrets {
    Secrets::new(&[9u8; 32])
}

fn stop(name: &str, nights: u16) -> Op {
    Op::AddStop { id: Uuid::new_v4(), name: name.into(), place: None, nights, tz: None, after: None }
}

fn item(day: Uuid, title: &str) -> (Uuid, Op) {
    let id = Uuid::new_v4();
    let op = Op::AddItem {
        id,
        day,
        kind: Kind::Activity,
        title: title.into(),
        start: None,
        end: None,
        place: None,
        notes: String::new(),
        optional: false,
        legs: vec![],
    };
    (id, op)
}

#[tokio::test]
async fn a_trip_survives_the_tables() {
    let Some(db) = Db::new().await else { return };
    let s = secrets();
    let me = users::create(&db.pool, "ada@example.com", Role::Admin).await.unwrap();
    let id = trips::create(&db.pool, &s, me, "Japan", Some(date(2027, 4, 1)), stop("Tokyo", 2)).await.unwrap();
    let trip = trips::change(&db.pool, &s, me, id, "you", Batch::op(stop("Kyoto", 1))).await.unwrap();
    let kyoto = trip.route()[1].id;
    let day = trip.ordered_days()[2].id;
    let stay = Stay {
        booking: Booking { id: Uuid::new_v4(), status: BookingStatus::Booked, provider: "Booking.com".into() },
        name: "Hotel Kanra".into(),
        place: None,
        check_in: Some(Time::new(15, 0, 0, 0).unwrap()),
        check_out: None,
    };
    let (flight, add) = item(day, "Flight");
    let leg = Leg {
        mode: Mode::Flight,
        carrier: "KL".into(),
        from: Endpoint { code: "AMS".into(), time: Some(Time::new(11, 55, 0, 0).unwrap()), ..Default::default() },
        to: Endpoint { code: "KIX".into(), day_offset: 1, tz: Some("Asia/Tokyo".into()), ..Default::default() },
    };
    let batch = Batch {
        ops: vec![
            Op::SetStay { stop: kyoto, stay: Some(stay.clone()) },
            add,
            Op::SetItem(ItemPatch {
                id: flight,
                kind: Some(Kind::Transit),
                legs: Some(vec![leg]),
                booking: Some(Some(Booking {
                    id: Uuid::new_v4(),
                    status: BookingStatus::Held,
                    provider: "KLM".into(),
                })),
                ..Default::default()
            }),
        ],
        ..Batch::default()
    };
    let after = trips::change(&db.pool, &s, me, id, "you", batch).await.unwrap();
    let mut conn = db.pool.acquire().await.unwrap();
    let loaded = trips::load(&mut conn, id).await.unwrap().unwrap();
    assert_eq!(loaded.title, after.title);
    let mut a = after.clone();
    let mut b = loaded.clone();
    for t in [&mut a, &mut b] {
        t.stops.sort_by_key(|s| s.id);
        t.days.sort_by_key(|d| d.id);
        t.items.sort_by_key(|i| i.id);
    }
    assert_eq!(a, b, "what was written is what loads");
    assert_eq!(loaded.stop(kyoto).unwrap().stay.as_ref(), Some(&stay));
    let f = loaded.item(flight).unwrap();
    assert_eq!(f.start, Some(Time::new(11, 55, 0, 0).unwrap()));
    assert_eq!(f.legs[0].to.tz.as_deref(), Some("Asia/Tokyo"));
    let journal: i64 = sqlx::query_scalar("SELECT count(*) FROM trip_changes WHERE trip = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(journal, 3);
    let list = trips::list(&db.pool, me).await.unwrap();
    assert_eq!((list[0].nights, list[0].stops.clone()), (3, vec!["Tokyo".to_string(), "Kyoto".to_string()]));
    drop(conn);
    db.drop().await;
}

#[tokio::test]
async fn other_peoples_trips_do_not_exist() {
    let Some(db) = Db::new().await else { return };
    let s = secrets();
    let me = users::create(&db.pool, "ada@example.com", Role::Admin).await.unwrap();
    let them = users::create(&db.pool, "mia@example.com", Role::User).await.unwrap();
    let id = trips::create(&db.pool, &s, me, "Japan", None, stop("Tokyo", 2)).await.unwrap();
    assert!(trips::owned(&db.pool, them, id).await.unwrap().is_none());
    let err = trips::change(&db.pool, &s, them, id, "you", Batch::op(stop("Osaka", 1))).await.unwrap_err();
    assert!(matches!(err, ChangeError::NotFound));
    assert!(!trips::delete(&db.pool, them, id).await.unwrap());
    assert!(trips::list(&db.pool, them).await.unwrap().is_empty());
    db.drop().await;
}

#[tokio::test]
async fn stale_forms_are_refused() {
    let Some(db) = Db::new().await else { return };
    let s = secrets();
    let me = users::create(&db.pool, "ada@example.com", Role::Admin).await.unwrap();
    let id = trips::create(&db.pool, &s, me, "Japan", None, stop("Tokyo", 2)).await.unwrap();
    let mut conn = db.pool.acquire().await.unwrap();
    let v = trips::versions(&mut conn, id).await.unwrap()[&id];
    let rename =
        |t: &str| Op::SetTrip { title: Some(t.into()), start_date: None, brief: None, home: None, end_place: None };
    trips::change(&db.pool, &s, me, id, "you", Batch::op(rename("Japan in spring")).expecting(id, v)).await.unwrap();
    // A second tab still showing the old version.
    let err =
        trips::change(&db.pool, &s, me, id, "you", Batch::op(rename("Nippon")).expecting(id, v)).await.unwrap_err();
    assert!(matches!(err, ChangeError::Stale));
    assert_eq!(trips::owned(&db.pool, me, id).await.unwrap().unwrap().title, "Japan in spring");
    drop(conn);
    db.drop().await;
}

#[tokio::test]
async fn one_writer_per_trip() {
    let Some(db) = Db::new().await else { return };
    let me = users::create(&db.pool, "ada@example.com", Role::Admin).await.unwrap();
    let id = trips::create(&db.pool, &secrets(), me, "Japan", None, stop("Tokyo", 1)).await.unwrap();
    let day = trips::owned(&db.pool, me, id).await.unwrap().unwrap().ordered_days()[0].id;
    // Many writers at once: without the lock, two would read the same day
    // and write clashing sort keys or lose an insert.
    let mut tasks = Vec::new();
    for n in 0..12 {
        let pool = db.pool.clone();
        tasks.push(tokio::spawn(async move {
            let (_, op) = item(day, &format!("plan {n}"));
            trips::change(&pool, &secrets(), me, id, "you", Batch::op(op)).await.map(|_| ())
        }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    let trip = trips::owned(&db.pool, me, id).await.unwrap().unwrap();
    let keys: Vec<i64> = trip.day_items(day).iter().map(|i| i.sort).collect();
    assert_eq!(keys.len(), 12);
    let mut uniq = keys.clone();
    uniq.dedup();
    assert_eq!(uniq.len(), 12, "every plan has its own place: {keys:?}");
    db.drop().await;
}

#[tokio::test]
async fn private_values_are_sealed() {
    let Some(db) = Db::new().await else { return };
    let s = secrets();
    let me = users::create(&db.pool, "ada@example.com", Role::Admin).await.unwrap();
    let them = users::create(&db.pool, "mia@example.com", Role::User).await.unwrap();
    let id = trips::create(&db.pool, &s, me, "Japan", None, stop("Tokyo", 1)).await.unwrap();
    let day = trips::owned(&db.pool, me, id).await.unwrap().unwrap().ordered_days()[0].id;
    let (plan, add) = item(day, "Flight");
    let pv = Uuid::new_v4();
    let batch = Batch {
        ops: vec![add],
        private: vec![PrivateWrite::Set {
            id: pv,
            owner: Owner::Item(plan),
            class: Class::BookingRefs,
            label: "Booking reference".into(),
            value: "X7KQ2B".into(),
        }],
        ..Batch::default()
    };
    trips::change(&db.pool, &s, me, id, "you", batch).await.unwrap();
    // Nowhere readable: not the value column, not the journal.
    let hits: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM private_values WHERE position('X7KQ2B'::bytea IN sealed) > 0) \
         + (SELECT count(*) FROM trip_changes WHERE ops::text LIKE '%X7KQ2B%')",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(hits, 0);
    let masked = trips::masked(&db.pool, &s, id).await.unwrap();
    assert_eq!((masked[0].owner_id, masked[0].masked.as_str()), (plan, "•••• 2B"));
    assert_eq!(trips::reveal(&db.pool, &s, me, id, pv).await.unwrap().unwrap().2, "X7KQ2B");
    assert!(trips::reveal(&db.pool, &s, them, id, pv).await.unwrap().is_none());
    // Copied onto another row, it does not open.
    let other = Uuid::new_v4();
    sqlx::query("INSERT INTO private_values (id, trip, owner_kind, owner_id, class, label, sealed) SELECT $1, trip, owner_kind, owner_id, class, label, sealed FROM private_values WHERE id = $2")
        .bind(other)
        .bind(pv)
        .execute(&db.pool)
        .await
        .unwrap();
    assert!(trips::reveal(&db.pool, &s, me, id, other).await.unwrap().is_none());
    // A value for a plan on someone else's trip is refused.
    let theirs = trips::create(&db.pool, &s, them, "Lisbon", None, stop("Lisbon", 1)).await.unwrap();
    let steal = Batch {
        private: vec![PrivateWrite::Set {
            id: pv,
            owner: Owner::Item(plan),
            class: Class::BookingRefs,
            label: "x".into(),
            value: "y".into(),
        }],
        ..Batch::default()
    };
    assert!(trips::change(&db.pool, &s, them, theirs, "you", steal).await.is_err());
    // The plan's values go with it when its day goes.
    trips::change(&db.pool, &s, me, id, "you", Batch::op(Op::RemoveItem { id: plan })).await.unwrap();
    let tokyo = trips::owned(&db.pool, me, id).await.unwrap().unwrap().route()[0].id;
    let fewer = Op::SetStop { id: tokyo, name: None, place: None, nights: Some(0), tz: None };
    trips::change(&db.pool, &s, me, id, "you", Batch::op(fewer)).await.unwrap();
    assert!(trips::masked(&db.pool, &s, id).await.unwrap().is_empty());
    db.drop().await;
}

#[tokio::test]
async fn removed_plans_wait_a_day() {
    let Some(db) = Db::new().await else { return };
    let s = secrets();
    let me = users::create(&db.pool, "ada@example.com", Role::Admin).await.unwrap();
    let id = trips::create(&db.pool, &s, me, "Japan", None, stop("Tokyo", 1)).await.unwrap();
    let day = trips::owned(&db.pool, me, id).await.unwrap().unwrap().ordered_days()[0].id;
    let (a, add_a) = item(day, "a");
    let (b, add_b) = item(day, "b");
    trips::change(&db.pool, &s, me, id, "you", Batch { ops: vec![add_a, add_b], ..Batch::default() }).await.unwrap();
    trips::change(&db.pool, &s, me, id, "you", Batch::op(Op::RemoveItem { id: a })).await.unwrap();
    trips::change(&db.pool, &s, me, id, "you", Batch::op(Op::RemoveItem { id: b })).await.unwrap();
    trips::change(&db.pool, &s, me, id, "you", Batch::op(Op::RestoreItem { id: a })).await.unwrap();
    // b was removed two days ago: the next change purges it for good.
    sqlx::query("UPDATE items SET deleted_at = now() - interval '2 days' WHERE id = $1")
        .bind(b)
        .execute(&db.pool)
        .await
        .unwrap();
    let after = trips::change(
        &db.pool,
        &s,
        me,
        id,
        "you",
        Batch::op(Op::SetDay { id: day, label: Some("Arrival".into()), notes: None }),
    )
    .await
    .unwrap();
    assert!(after.item(a).is_some_and(|i| !i.deleted));
    assert!(after.item(b).is_none());
    let err = trips::change(&db.pool, &s, me, id, "you", Batch::op(Op::RestoreItem { id: b })).await.unwrap_err();
    assert!(matches!(err, ChangeError::Refused(_)));
    db.drop().await;
}

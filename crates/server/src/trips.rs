//! Trips in Postgres. `load` builds core's `Trip` from its tables;
//! `change` is the only way a trip is written: under one advisory lock per
//! trip it checks the versions a form showed, applies the operations in
//! core, writes the rows that changed, stores private values sealed, and
//! journals the batch. Every query names the owner or a trip already
//! checked against it.

use std::collections::{HashMap, HashSet};

use jiff::civil::{Date, Time};
use jiff_sqlx::ToSqlx;
use sqlx::{PgConnection, PgPool, Row};
use tabidachi_core::ops::{self, Env, Op};
use tabidachi_core::private::{self, Class};
use tabidachi_core::trip::{Booking, BookingStatus, Day, Endpoint, Item, Kind, Leg, Mode, Stay, Stop, Trip};
use uuid::Uuid;

use crate::clock;
use crate::crypto::Secrets;

/// Removed stops and plans stay this long for Undo.
const UNDO_HOURS: i32 = 24;

#[derive(Debug, thiserror::Error)]
pub enum ChangeError {
    #[error("no such trip")]
    NotFound,
    /// A version the form showed is no longer current.
    #[error("this changed in another tab or window")]
    Stale,
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<ops::Refused> for ChangeError {
    fn from(r: ops::Refused) -> Self {
        ChangeError::Refused(r.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Trip,
    Stop(Uuid),
    Item(Uuid),
}

impl Owner {
    fn kind(self) -> &'static str {
        match self {
            Owner::Trip => "trip",
            Owner::Stop(_) => "stop",
            Owner::Item(_) => "item",
        }
    }

    fn id(self, trip: Uuid) -> Uuid {
        match self {
            Owner::Trip => trip,
            Owner::Stop(id) | Owner::Item(id) => id,
        }
    }
}

/// A change to a sealed value, applied with the operations.
#[derive(Debug, Clone)]
pub enum PrivateWrite {
    /// Insert (new id) or replace (existing id) a value.
    Set {
        id: Uuid,
        owner: Owner,
        class: Class,
        label: String,
        value: String,
    },
    Clear {
        id: Uuid,
    },
}

/// One change: operations, sealed values, and the versions the form saw
/// (row id, version), which must still be current.
#[derive(Debug, Default)]
pub struct Batch {
    pub ops: Vec<Op>,
    pub private: Vec<PrivateWrite>,
    pub expect: Vec<(Uuid, i64)>,
}

impl Batch {
    pub fn op(op: Op) -> Self {
        Batch { ops: vec![op], ..Batch::default() }
    }

    pub fn expecting(mut self, row: Uuid, version: i64) -> Self {
        self.expect.push((row, version));
        self
    }
}

/// A new trip with its first stop; returns its id.
pub async fn create(
    pool: &PgPool,
    secrets: &Secrets,
    owner: Uuid,
    title: &str,
    start: Option<Date>,
    first: Op,
) -> Result<Uuid, ChangeError> {
    let id = Uuid::new_v4();
    let title = title.trim();
    if title.is_empty() || title.chars().count() > ops::MAX_TITLE {
        return Err(ChangeError::Refused("Give the trip a name (at most 200 characters).".into()));
    }
    sqlx::query("INSERT INTO trips (id, owner, title, start_date) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(owner)
        .bind(title)
        .bind(start.map(|d| d.to_sqlx()))
        .execute(pool)
        .await?;
    if let Err(e) = change(pool, secrets, owner, id, "you", Batch::op(first)).await {
        sqlx::query("DELETE FROM trips WHERE id = $1").bind(id).execute(pool).await?;
        return Err(e);
    }
    Ok(id)
}

/// Delete a trip and everything in it.
pub async fn delete(pool: &PgPool, owner: Uuid, trip: Uuid) -> Result<bool, sqlx::Error> {
    let r = sqlx::query("DELETE FROM trips WHERE id = $1 AND owner = $2").bind(trip).bind(owner).execute(pool).await?;
    Ok(r.rows_affected() == 1)
}

/// Apply `batch` to `trip` as `actor` ("you" for edits by hand).
pub async fn change(
    pool: &PgPool,
    secrets: &Secrets,
    owner: Uuid,
    trip_id: Uuid,
    actor: &str,
    batch: Batch,
) -> Result<Trip, ChangeError> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 7))").bind(trip_id).execute(&mut *tx).await?;
    let owned: Option<Uuid> = sqlx::query_scalar("SELECT id FROM trips WHERE id = $1 AND owner = $2")
        .bind(trip_id)
        .bind(owner)
        .fetch_optional(&mut *tx)
        .await?;
    if owned.is_none() {
        return Err(ChangeError::NotFound);
    }
    purge(&mut tx, trip_id).await?;
    if !batch.expect.is_empty() {
        let now = versions(&mut tx, trip_id).await?;
        if batch.expect.iter().any(|(row, v)| now.get(row) != Some(v)) {
            return Err(ChangeError::Stale);
        }
    }

    let before = load(&mut tx, trip_id).await?.ok_or(ChangeError::NotFound)?;
    let mut after = before.clone();
    {
        let mut new_id = Uuid::new_v4;
        let zone_ok = |z: &str| clock::zone(z).is_some();
        let mut env = Env { new_id: &mut new_id, zone_ok: &zone_ok };
        ops::apply_all(&mut after, &batch.ops, &mut env)?;
    }
    let diff = ops::diff(&before, &after);
    check_places(&mut tx, owner, &after, &diff).await?;
    write(&mut tx, &after, &diff).await?;
    write_private(&mut tx, secrets, &after, &batch.private).await?;
    // Plans dropped with their day take their sealed values along.
    sqlx::query(
        "DELETE FROM private_values p WHERE p.trip = $1 AND p.owner_kind <> 'trip' \
         AND NOT EXISTS (SELECT 1 FROM items i WHERE i.id = p.owner_id) \
         AND NOT EXISTS (SELECT 1 FROM stops s WHERE s.id = p.owner_id)",
    )
    .bind(trip_id)
    .execute(&mut *tx)
    .await?;

    let journal = journal(&batch);
    sqlx::query("UPDATE trips SET updated_at = now() WHERE id = $1").bind(trip_id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO trip_changes (trip, user_id, actor, ops) VALUES ($1, $2, $3, $4)")
        .bind(trip_id)
        .bind(owner)
        .bind(actor)
        .bind(sqlx::types::Json(journal))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(after)
}

/// The operations as JSON, with every private value left out.
fn journal(batch: &Batch) -> serde_json::Value {
    journal_of(&batch.ops, &batch.private)
}

pub(crate) fn journal_of(ops: &[Op], private: &[PrivateWrite]) -> serde_json::Value {
    let mut out: Vec<serde_json::Value> =
        ops.iter().map(|o| serde_json::to_value(o).unwrap_or(serde_json::Value::Null)).collect();
    for p in private {
        out.push(match p {
            PrivateWrite::Set { id, owner, class, .. } => serde_json::json!({
                "op": "set_private", "id": id, "owner": owner.kind(), "class": class.as_str()
            }),
            PrivateWrite::Clear { id } => serde_json::json!({ "op": "clear_private", "id": id }),
        });
    }
    serde_json::Value::Array(out)
}

async fn purge(conn: &mut PgConnection, trip: Uuid) -> Result<(), sqlx::Error> {
    for table in ["items", "stops"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE trip = $1 AND deleted_at < now() - make_interval(hours => $2)"
        )))
        .bind(trip)
        .bind(UNDO_HOURS)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Current version of every row in the trip, keyed by row id (the trip's
/// own row included).
pub async fn versions(conn: &mut PgConnection, trip: Uuid) -> Result<HashMap<Uuid, i64>, sqlx::Error> {
    let rows: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT id, version FROM trips WHERE id = $1 \
         UNION ALL SELECT id, version FROM stops WHERE trip = $1 \
         UNION ALL SELECT id, version FROM days WHERE trip = $1 \
         UNION ALL SELECT id, version FROM items WHERE trip = $1",
    )
    .bind(trip)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Write a trip built outside the operations' usual path (an import):
/// the same place check and row writes as [`change`].
pub(crate) async fn write_built(
    conn: &mut PgConnection,
    owner: Uuid,
    trip: &Trip,
    d: &ops::Changes,
) -> Result<(), ChangeError> {
    check_places(&mut *conn, owner, trip, d).await?;
    write(conn, trip, d).await?;
    Ok(())
}

pub(crate) async fn write_private_in(
    conn: &mut PgConnection,
    secrets: &Secrets,
    trip: &Trip,
    writes: &[PrivateWrite],
) -> Result<(), ChangeError> {
    write_private(conn, secrets, trip, writes).await
}

/// Every place a changed row points at must be one of the owner's.
async fn check_places(conn: &mut PgConnection, owner: Uuid, t: &Trip, d: &ops::Changes) -> Result<(), ChangeError> {
    let mut ids: HashSet<Uuid> = HashSet::new();
    for s in t.stops.iter().filter(|s| d.stops.contains(&s.id)) {
        ids.extend(s.place);
        ids.extend(s.stay.as_ref().and_then(|st| st.place));
    }
    for i in t.items.iter().filter(|i| d.items.contains(&i.id)) {
        ids.extend(i.place);
        for l in &i.legs {
            ids.extend(l.from.place);
            ids.extend(l.to.place);
        }
    }
    if ids.is_empty() {
        return Ok(());
    }
    let ids: Vec<Uuid> = ids.into_iter().collect();
    let found: i64 = sqlx::query_scalar("SELECT count(*) FROM places WHERE owner = $1 AND id = ANY($2)")
        .bind(owner)
        .bind(&ids)
        .fetch_one(conn)
        .await?;
    if found != ids.len() as i64 {
        return Err(ChangeError::Refused("That place is not one of yours; search for it again.".into()));
    }
    Ok(())
}

fn t(v: Option<Time>) -> Option<jiff_sqlx::Time> {
    v.map(|t| t.to_sqlx())
}

async fn write(conn: &mut PgConnection, trip: &Trip, d: &ops::Changes) -> Result<(), sqlx::Error> {
    if d.trip {
        sqlx::query(
            "UPDATE trips SET title = $2, start_date = $3, brief = $4, home = $5, end_place = $6, \
             version = version + 1 WHERE id = $1",
        )
        .bind(trip.id)
        .bind(&trip.title)
        .bind(trip.start_date.map(|d| d.to_sqlx()))
        .bind(sqlx::types::Json(&trip.brief))
        .bind(trip.home)
        .bind(trip.end_place)
        .execute(&mut *conn)
        .await?;
    }
    for s in trip.stops.iter().filter(|s| d.stops.contains(&s.id)) {
        sqlx::query(
            "INSERT INTO stops (id, trip, sort, name, place, nights, tz, deleted_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, CASE WHEN $8 THEN now() END) \
             ON CONFLICT (id) DO UPDATE SET sort = $3, name = $4, place = $5, nights = $6, tz = $7, \
             deleted_at = CASE WHEN $8 THEN COALESCE(stops.deleted_at, now()) END, version = stops.version + 1",
        )
        .bind(s.id)
        .bind(trip.id)
        .bind(s.sort)
        .bind(&s.name)
        .bind(s.place)
        .bind(s.nights as i16)
        .bind(&s.tz)
        .bind(s.deleted)
        .execute(&mut *conn)
        .await?;
        sqlx::query("DELETE FROM bookings WHERE stop = $1").bind(s.id).execute(&mut *conn).await?;
        if let Some(st) = &s.stay {
            sqlx::query(
                "INSERT INTO bookings (id, trip, stop, status, provider, name, place, check_in, check_out) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            )
            .bind(st.booking.id)
            .bind(trip.id)
            .bind(s.id)
            .bind(st.booking.status.as_str())
            .bind(&st.booking.provider)
            .bind(&st.name)
            .bind(st.place)
            .bind(t(st.check_in))
            .bind(t(st.check_out))
            .execute(&mut *conn)
            .await?;
        }
    }
    for day in trip.days.iter().filter(|x| d.days.contains(&x.id)) {
        sqlx::query(
            "INSERT INTO days (id, trip, stop, idx, label, notes) VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (id) DO UPDATE SET stop = $3, idx = $4, label = $5, notes = $6, version = days.version + 1",
        )
        .bind(day.id)
        .bind(trip.id)
        .bind(day.stop)
        .bind(day.index as i16)
        .bind(&day.label)
        .bind(&day.notes)
        .execute(&mut *conn)
        .await?;
    }
    for i in trip.items.iter().filter(|x| d.items.contains(&x.id)) {
        sqlx::query(
            "INSERT INTO items (id, trip, day, kind, title, start_time, end_time, duration_min, place, notes, url, \
             optional, sort, deleted_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, CASE WHEN $14 THEN now() END) \
             ON CONFLICT (id) DO UPDATE SET day = $3, kind = $4, title = $5, start_time = $6, end_time = $7, \
             duration_min = $8, place = $9, notes = $10, url = $11, optional = $12, sort = $13, \
             deleted_at = CASE WHEN $14 THEN COALESCE(items.deleted_at, now()) END, version = items.version + 1",
        )
        .bind(i.id)
        .bind(trip.id)
        .bind(i.day)
        .bind(i.kind.as_str())
        .bind(&i.title)
        .bind(t(i.start))
        .bind(t(i.end))
        .bind(i.duration_min.map(i32::from))
        .bind(i.place)
        .bind(&i.notes)
        .bind(&i.url)
        .bind(i.optional)
        .bind(i.sort)
        .bind(i.deleted)
        .execute(&mut *conn)
        .await?;
        sqlx::query("DELETE FROM transit_legs WHERE item = $1").bind(i.id).execute(&mut *conn).await?;
        for (n, l) in i.legs.iter().enumerate() {
            sqlx::query(
                "INSERT INTO transit_legs (item, seq, mode, carrier, from_name, from_code, from_place, from_time, \
                 from_offset, from_tz, to_name, to_code, to_place, to_time, to_offset, to_tz) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
            )
            .bind(i.id)
            .bind(n as i16)
            .bind(l.mode.as_str())
            .bind(&l.carrier)
            .bind(&l.from.name)
            .bind(&l.from.code)
            .bind(l.from.place)
            .bind(t(l.from.time))
            .bind(i16::from(l.from.day_offset))
            .bind(&l.from.tz)
            .bind(&l.to.name)
            .bind(&l.to.code)
            .bind(l.to.place)
            .bind(t(l.to.time))
            .bind(i16::from(l.to.day_offset))
            .bind(&l.to.tz)
            .execute(&mut *conn)
            .await?;
        }
        sqlx::query("DELETE FROM bookings WHERE item = $1").bind(i.id).execute(&mut *conn).await?;
        if let Some(b) = &i.booking {
            sqlx::query("INSERT INTO bookings (id, trip, item, status, provider) VALUES ($1, $2, $3, $4, $5)")
                .bind(b.id)
                .bind(trip.id)
                .bind(i.id)
                .bind(b.status.as_str())
                .bind(&b.provider)
                .execute(&mut *conn)
                .await?;
        }
    }
    for (table, gone) in [("items", &d.gone_items), ("days", &d.gone_days), ("stops", &d.gone_stops)] {
        if !gone.is_empty() {
            sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE trip = $1 AND id = ANY($2)")))
                .bind(trip.id)
                .bind(gone)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

/// Associated data for a sealed value: bound to its row and class.
fn aad(id: Uuid, class: Class) -> Vec<u8> {
    [id.as_bytes().as_slice(), b"/", class.as_str().as_bytes()].concat()
}

async fn write_private(
    conn: &mut PgConnection,
    secrets: &Secrets,
    trip: &Trip,
    writes: &[PrivateWrite],
) -> Result<(), ChangeError> {
    for w in writes {
        match w {
            PrivateWrite::Set { id, owner, class, label, value } => {
                let exists = match owner {
                    Owner::Trip => true,
                    Owner::Stop(s) => trip.stop(*s).is_some(),
                    Owner::Item(i) => trip.item(*i).is_some(),
                };
                if !exists {
                    return Err(ChangeError::Refused("That plan is not on this trip.".into()));
                }
                let value = value.trim();
                let label = label.trim();
                if value.is_empty() || value.chars().count() > private::MAX_VALUE {
                    return Err(ChangeError::Refused(format!(
                        "A private value needs 1 to {} characters.",
                        private::MAX_VALUE
                    )));
                }
                if label.is_empty() || label.chars().count() > private::MAX_LABEL {
                    return Err(ChangeError::Refused("Give the value a short label.".into()));
                }
                let sealed = secrets.seal(value, &aad(*id, *class));
                // An existing id must already belong to this trip.
                let r = sqlx::query(
                    "INSERT INTO private_values (id, trip, owner_kind, owner_id, class, label, sealed) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7) \
                     ON CONFLICT (id) DO UPDATE SET class = $5, label = $6, sealed = $7 \
                     WHERE private_values.trip = $2 AND private_values.owner_id = $4",
                )
                .bind(id)
                .bind(trip.id)
                .bind(owner.kind())
                .bind(owner.id(trip.id))
                .bind(class.as_str())
                .bind(label)
                .bind(sealed)
                .execute(&mut *conn)
                .await?;
                if r.rows_affected() != 1 {
                    return Err(ChangeError::Refused("That private value is not on this trip.".into()));
                }
            }
            PrivateWrite::Clear { id } => {
                sqlx::query("DELETE FROM private_values WHERE id = $1 AND trip = $2")
                    .bind(id)
                    .bind(trip.id)
                    .execute(&mut *conn)
                    .await?;
            }
        }
    }
    Ok(())
}

/// A private value as pages see it: masked, never the value.
#[derive(Debug, Clone)]
pub struct Masked {
    pub id: Uuid,
    pub owner_id: Uuid,
    pub class: Class,
    pub label: String,
    pub masked: String,
}

/// Every private value of a trip, masked. Values that no longer open
/// (another secret key) are shown as unreadable, never dropped.
pub async fn masked(pool: &PgPool, secrets: &Secrets, trip: Uuid) -> Result<Vec<Masked>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, String, String, Vec<u8>)> = sqlx::query_as(
        "SELECT id, owner_id, class, label, sealed FROM private_values WHERE trip = $1 ORDER BY created_at, id",
    )
    .bind(trip)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, owner_id, class, label, sealed)| {
            let class = Class::parse(&class)?;
            let masked = match secrets.open(&sealed, &aad(id, class)) {
                Ok(v) => private::mask(&v),
                Err(_) => "unreadable".into(),
            };
            Some(Masked { id, owner_id, class, label, masked })
        })
        .collect())
}

/// A private value in the clear, for exports and share links.
#[derive(Debug, Clone)]
pub struct Opened {
    pub id: Uuid,
    pub owner_id: Uuid,
    pub class: Class,
    pub label: String,
    pub value: String,
}

/// Every private value of a trip that still opens. Callers check the owner
/// (or the share link) and filter by class before anything leaves.
pub async fn opened(pool: &PgPool, secrets: &Secrets, trip: Uuid) -> Result<Vec<Opened>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, String, String, Vec<u8>)> = sqlx::query_as(
        "SELECT id, owner_id, class, label, sealed FROM private_values WHERE trip = $1 ORDER BY created_at, id",
    )
    .bind(trip)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, owner_id, class, label, sealed)| {
            let class = Class::parse(&class)?;
            let value = secrets.open(&sealed, &aad(id, class)).ok()?;
            Some(Opened { id, owner_id, class, label, value })
        })
        .collect())
}

/// One private value in the clear, for Reveal. Owner-checked.
pub async fn reveal(
    pool: &PgPool,
    secrets: &Secrets,
    owner: Uuid,
    trip: Uuid,
    id: Uuid,
) -> Result<Option<(Class, String, String)>, sqlx::Error> {
    let row: Option<(String, String, Vec<u8>)> = sqlx::query_as(
        "SELECT p.class, p.label, p.sealed FROM private_values p JOIN trips t ON t.id = p.trip \
         WHERE p.id = $1 AND p.trip = $2 AND t.owner = $3",
    )
    .bind(id)
    .bind(trip)
    .bind(owner)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|(class, label, sealed)| {
        let class = Class::parse(&class)?;
        let value = secrets.open(&sealed, &aad(id, class)).ok()?;
        Some((class, label, value))
    }))
}

fn parse<T>(s: &str, f: fn(&str) -> Option<T>) -> Result<T, sqlx::Error> {
    f(s).ok_or_else(|| sqlx::Error::Decode(format!("unexpected value {s:?}").into()))
}

fn time(v: Option<jiff_sqlx::Time>) -> Option<Time> {
    v.map(|t| t.to_jiff())
}

/// The whole trip, removed stops and plans included (for Undo). None
/// when it does not exist; callers check the owner first.
pub async fn load(conn: &mut PgConnection, id: Uuid) -> Result<Option<Trip>, sqlx::Error> {
    let Some(row) = sqlx::query("SELECT title, start_date, brief, home, end_place FROM trips WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(None);
    };
    let start: Option<jiff_sqlx::Date> = row.try_get("start_date")?;
    let brief: serde_json::Value = row.try_get("brief")?;
    let mut trip = Trip {
        id,
        title: row.try_get("title")?,
        start_date: start.map(|d| d.to_jiff()),
        // A stored brief the core no longer reads becomes empty, not an error.
        brief: serde_json::from_value(brief).unwrap_or_default(),
        home: row.try_get("home")?,
        end_place: row.try_get("end_place")?,
        ..Trip::default()
    };
    for r in sqlx::query(
        "SELECT s.id, s.sort, s.name, s.place, s.nights, s.tz, s.deleted_at IS NOT NULL AS deleted, \
         b.id AS b_id, b.status, b.provider, b.name AS b_name, b.place AS b_place, b.check_in, b.check_out \
         FROM stops s LEFT JOIN bookings b ON b.stop = s.id WHERE s.trip = $1",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?
    {
        let b_id: Option<Uuid> = r.try_get("b_id")?;
        let stay = match b_id {
            Some(b) => Some(Stay {
                booking: Booking {
                    id: b,
                    status: parse(&r.try_get::<String, _>("status")?, BookingStatus::parse)?,
                    provider: r.try_get("provider")?,
                },
                name: r.try_get("b_name")?,
                place: r.try_get("b_place")?,
                check_in: time(r.try_get("check_in")?),
                check_out: time(r.try_get("check_out")?),
            }),
            None => None,
        };
        let nights: i16 = r.try_get("nights")?;
        trip.stops.push(Stop {
            id: r.try_get("id")?,
            sort: r.try_get("sort")?,
            name: r.try_get("name")?,
            place: r.try_get("place")?,
            nights: nights as u16,
            tz: r.try_get("tz")?,
            stay,
            deleted: r.try_get("deleted")?,
        });
    }
    for r in sqlx::query("SELECT id, stop, idx, label, notes FROM days WHERE trip = $1")
        .bind(id)
        .fetch_all(&mut *conn)
        .await?
    {
        let idx: i16 = r.try_get("idx")?;
        trip.days.push(Day {
            id: r.try_get("id")?,
            stop: r.try_get("stop")?,
            index: idx as u16,
            label: r.try_get("label")?,
            notes: r.try_get("notes")?,
        });
    }
    let mut legs: HashMap<Uuid, Vec<Leg>> = HashMap::new();
    for r in sqlx::query(
        "SELECT l.* FROM transit_legs l JOIN items i ON i.id = l.item WHERE i.trip = $1 ORDER BY l.item, l.seq",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?
    {
        let end = |p: &str| -> Result<Endpoint, sqlx::Error> {
            let off: i16 = r.try_get(format!("{p}_offset").as_str())?;
            Ok(Endpoint {
                name: r.try_get(format!("{p}_name").as_str())?,
                code: r.try_get(format!("{p}_code").as_str())?,
                place: r.try_get(format!("{p}_place").as_str())?,
                time: time(r.try_get(format!("{p}_time").as_str())?),
                day_offset: off as i8,
                tz: r.try_get(format!("{p}_tz").as_str())?,
            })
        };
        let leg = Leg {
            mode: parse(&r.try_get::<String, _>("mode")?, Mode::parse)?,
            carrier: r.try_get("carrier")?,
            from: end("from")?,
            to: end("to")?,
        };
        legs.entry(r.try_get("item")?).or_default().push(leg);
    }
    for r in sqlx::query(
        "SELECT i.id, i.day, i.kind, i.title, i.start_time, i.end_time, i.duration_min, i.place, i.notes, i.url, \
         i.optional, i.sort, i.deleted_at IS NOT NULL AS deleted, b.id AS b_id, b.status, b.provider \
         FROM items i LEFT JOIN bookings b ON b.item = i.id WHERE i.trip = $1",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?
    {
        let item_id: Uuid = r.try_get("id")?;
        let b_id: Option<Uuid> = r.try_get("b_id")?;
        let booking = match b_id {
            Some(b) => Some(Booking {
                id: b,
                status: parse(&r.try_get::<String, _>("status")?, BookingStatus::parse)?,
                provider: r.try_get("provider")?,
            }),
            None => None,
        };
        let duration: Option<i32> = r.try_get("duration_min")?;
        trip.items.push(Item {
            id: item_id,
            day: r.try_get("day")?,
            kind: parse(&r.try_get::<String, _>("kind")?, Kind::parse)?,
            title: r.try_get("title")?,
            start: time(r.try_get("start_time")?),
            end: time(r.try_get("end_time")?),
            duration_min: duration.map(|d| d as u16),
            place: r.try_get("place")?,
            notes: r.try_get("notes")?,
            url: r.try_get("url")?,
            optional: r.try_get("optional")?,
            sort: r.try_get("sort")?,
            booking,
            legs: legs.remove(&item_id).unwrap_or_default(),
            deleted: r.try_get("deleted")?,
        });
    }
    Ok(Some(trip))
}

/// A trip as share links show it: the brief (planning material) and home
/// (where the family lives) left out (milestone 5).
pub fn for_sharing(mut t: Trip) -> Trip {
    t.brief = Default::default();
    t.home = None;
    t.end_place = None;
    t
}

/// A trip the owner may open: loaded, or None (another person's trip is
/// simply not found).
pub async fn owned(pool: &PgPool, owner: Uuid, id: Uuid) -> Result<Option<Trip>, sqlx::Error> {
    let mut conn = pool.acquire().await?;
    let mine: Option<Uuid> = sqlx::query_scalar("SELECT id FROM trips WHERE id = $1 AND owner = $2")
        .bind(id)
        .bind(owner)
        .fetch_optional(&mut *conn)
        .await?;
    if mine.is_none() {
        return Ok(None);
    }
    load(&mut conn, id).await
}

/// A trip on the Trips page.
#[derive(Debug, Clone)]
pub struct Summary {
    pub id: Uuid,
    pub title: String,
    pub start_date: Option<Date>,
    pub nights: i64,
    pub stops: Vec<String>,
    pub cover: Option<Uuid>,
    pub accent: Option<String>,
}

pub async fn list(pool: &PgPool, owner: Uuid) -> Result<Vec<Summary>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT t.id, t.title, t.start_date, f.cover, f.accent, \
         COALESCE(SUM(s.nights) FILTER (WHERE s.id IS NOT NULL AND s.deleted_at IS NULL), 0) AS nights, \
         COALESCE(array_agg(s.name ORDER BY s.sort) FILTER (WHERE s.id IS NOT NULL AND s.deleted_at IS NULL), '{}') AS stops \
         FROM trips t LEFT JOIN stops s ON s.trip = t.id \
         LEFT JOIN LATERAL (SELECT st.cover, i.accent FROM stops st JOIN images i ON i.id = st.cover \
           WHERE st.trip = t.id AND st.deleted_at IS NULL ORDER BY st.sort LIMIT 1) f ON true \
         WHERE t.owner = $1 GROUP BY t.id, f.cover, f.accent ORDER BY t.start_date NULLS LAST, t.created_at",
    )
    .bind(owner)
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|r| {
            let start: Option<jiff_sqlx::Date> = r.try_get("start_date")?;
            Ok(Summary {
                id: r.try_get("id")?,
                title: r.try_get("title")?,
                start_date: start.map(|d| d.to_jiff()),
                nights: r.try_get("nights")?,
                stops: r.try_get("stops")?,
                cover: r.try_get("cover")?,
                accent: r.try_get("accent")?,
            })
        })
        .collect()
}

/// A stop's cover, as views show it.
#[derive(Debug, Clone)]
pub struct Cover {
    pub image: Uuid,
    pub accent: String,
    pub source: String,
    pub source_url: String,
    pub author: String,
    pub license: String,
}

/// Every photo in a trip: stops' covers and plans' photos, by the stop's or
/// the plan's id (ids never collide, so views look either up here).
pub async fn covers(pool: &PgPool, trip: Uuid) -> Result<HashMap<Uuid, Cover>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, String, String, String, String, String)> = sqlx::query_as(
        "SELECT s.id, i.id, i.accent, i.source, i.source_url, i.author, i.license \
         FROM stops s JOIN images i ON i.id = s.cover WHERE s.trip = $1 \
         UNION ALL SELECT it.id, i.id, i.accent, i.source, i.source_url, i.author, i.license \
         FROM items it JOIN images i ON i.id = it.image WHERE it.trip = $1",
    )
    .bind(trip)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(of, image, accent, source, source_url, author, license)| {
            (of, Cover { image, accent, source, source_url, author, license })
        })
        .collect())
}

/// What has a photo slot: a stop (its cover) or a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoOf {
    Stop(Uuid),
    Item(Uuid),
}

impl PhotoOf {
    pub fn id(self) -> Uuid {
        match self {
            PhotoOf::Stop(id) | PhotoOf::Item(id) => id,
        }
    }
}

/// What `set_photo` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Photoed {
    /// Set; the photo it replaced, if any.
    Set(Option<Uuid>),
    /// Left alone: it has a photo and only an empty slot was to be filled.
    Kept,
}

/// Set (or clear) a stop's cover; returns the cover it replaced.
pub async fn set_cover(
    pool: &PgPool,
    owner: Uuid,
    trip: Uuid,
    stop: Uuid,
    image: Option<Uuid>,
) -> Result<Option<Uuid>, ChangeError> {
    match set_photo(pool, owner, trip, PhotoOf::Stop(stop), image, false).await? {
        Photoed::Set(old) => Ok(old),
        Photoed::Kept => Ok(None),
    }
}

/// Set (or clear) a stop's or a plan's photo. Photos sit outside the
/// operations (they are presentation the server fetches), but the same
/// lock and journal apply. `only_if_empty`: a background lookup never
/// replaces a photo someone chose meanwhile.
pub async fn set_photo(
    pool: &PgPool,
    owner: Uuid,
    trip: Uuid,
    of: PhotoOf,
    image: Option<Uuid>,
    only_if_empty: bool,
) -> Result<Photoed, ChangeError> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 7))").bind(trip).execute(&mut *tx).await?;
    let (current, update, op) = match of {
        PhotoOf::Stop(_) => (
            "SELECT x.cover FROM stops x JOIN trips t ON t.id = x.trip \
             WHERE x.id = $1 AND t.id = $2 AND t.owner = $3 AND x.deleted_at IS NULL",
            "UPDATE stops SET cover = $2 WHERE id = $1",
            serde_json::json!([{ "op": "set_cover", "stop": of.id(), "image": image }]),
        ),
        PhotoOf::Item(_) => (
            "SELECT x.image FROM items x JOIN trips t ON t.id = x.trip \
             WHERE x.id = $1 AND t.id = $2 AND t.owner = $3 AND x.deleted_at IS NULL",
            "UPDATE items SET image = $2 WHERE id = $1",
            serde_json::json!([{ "op": "set_photo", "item": of.id(), "image": image }]),
        ),
    };
    let old: Option<Option<Uuid>> =
        sqlx::query_scalar(current).bind(of.id()).bind(trip).bind(owner).fetch_optional(&mut *tx).await?;
    let Some(old) = old else { return Err(ChangeError::NotFound) };
    if only_if_empty && old.is_some() {
        return Ok(Photoed::Kept);
    }
    if let Some(img) = image {
        let mine: Option<Uuid> = sqlx::query_scalar("SELECT id FROM images WHERE id = $1 AND owner = $2")
            .bind(img)
            .bind(owner)
            .fetch_optional(&mut *tx)
            .await?;
        if mine.is_none() {
            return Err(ChangeError::NotFound);
        }
    }
    sqlx::query(update).bind(of.id()).bind(image).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO trip_changes (trip, user_id, actor, ops) VALUES ($1, $2, 'you', $3)")
        .bind(trip)
        .bind(owner)
        .bind(sqlx::types::Json(op))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Photoed::Set(old))
}

/// A picture's owner, for serving it.
pub async fn image_owner(pool: &PgPool, id: Uuid) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar("SELECT owner FROM images WHERE id = $1").bind(id).fetch_optional(pool).await
}

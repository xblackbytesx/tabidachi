//! Trips in and out: staged imports, writing a built trip, the trip
//! document, and the trip's read-only extras (AGENTS.md, milestone 3).

use std::collections::HashMap;

use jiff_sqlx::ToSqlx;
use sqlx::{PgConnection, PgPool};
use tabidachi_core::build::Built;
use tabidachi_core::document::{self, DocCover, DocPlace, DocPrivate, Document, Extras};
use tabidachi_core::extras::Phrasebook;
use tabidachi_core::ops::{self, Env, Refused};
use tabidachi_core::private::{self, Class};
use uuid::Uuid;

use crate::crypto::Secrets;
use crate::trips::{self, ChangeError, Owner, PrivateWrite};
use crate::{clock, geo};

/// How long a staged import waits for "Import" or "Cancel".
const PENDING_HOURS: i32 = 24;
/// Staged imports one person may have open at once.
const MAX_PENDING: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    V1,
    V2,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::V1 => "v1",
            Kind::V2 => "v2",
        }
    }

    fn parse(s: &str) -> Option<Kind> {
        match s {
            "v1" => Some(Kind::V1),
            "v2" => Some(Kind::V2),
            _ => None,
        }
    }
}

/// What a file is, from its shape: a v2 document names its format, a v1
/// export has legs. Anything else is refused with the reason.
pub fn sniff(raw: &str) -> Result<Kind, Refused> {
    if raw.len() > tabidachi_core::import_v1::MAX_BYTES {
        return Err(Refused("That file is larger than 5 MB.".into()));
    }
    let v: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| Refused(format!("This is not a trip file: it is not JSON ({e}).")))?;
    if v.get("format").and_then(|f| f.as_str()) == Some(document::FORMAT) {
        Ok(Kind::V2)
    } else if v.get("legs").is_some_and(|l| l.is_array()) {
        Ok(Kind::V1)
    } else {
        Err(Refused("This is neither a Tabidachi v1 export nor a v2 trip file.".into()))
    }
}

pub(crate) fn aad(id: Uuid) -> Vec<u8> {
    [id.as_bytes().as_slice(), b"/import"].concat()
}

/// Drop expired previews: their sealed files hold the upload's private
/// values, so they go when the day is up, not at the next import.
pub async fn sweep(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let r = sqlx::query("DELETE FROM imports WHERE status = 'pending' AND expires_at < now()").execute(pool).await?;
    Ok(r.rows_affected())
}

/// Keep `raw` sealed for the preview; returns the import's id.
pub async fn stage(pool: &PgPool, secrets: &Secrets, owner: Uuid, kind: Kind, raw: &str) -> Result<Uuid, ChangeError> {
    sweep(pool).await?;
    let open: i64 = sqlx::query_scalar("SELECT count(*) FROM imports WHERE owner = $1 AND status = 'pending'")
        .bind(owner)
        .fetch_one(pool)
        .await?;
    if open >= MAX_PENDING {
        return Err(ChangeError::Refused("Finish or cancel an open import first.".into()));
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO imports (id, owner, kind, status, sealed, expires_at) \
         VALUES ($1, $2, $3, 'pending', $4, now() + make_interval(hours => $5))",
    )
    .bind(id)
    .bind(owner)
    .bind(kind.as_str())
    .bind(secrets.seal(raw, &aad(id)))
    .bind(PENDING_HOURS)
    .execute(pool)
    .await?;
    Ok(id)
}

/// A staged file, opened. None when it is not this person's, is done, or
/// has expired.
pub async fn pending(
    pool: &PgPool,
    secrets: &Secrets,
    owner: Uuid,
    id: Uuid,
) -> Result<Option<(Kind, String)>, sqlx::Error> {
    let row: Option<(String, Vec<u8>)> = sqlx::query_as(
        "SELECT kind, sealed FROM imports WHERE id = $1 AND owner = $2 AND status = 'pending' AND expires_at > now()",
    )
    .bind(id)
    .bind(owner)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|(k, sealed)| Some((Kind::parse(&k)?, secrets.open(&sealed, &aad(id)).ok()?))))
}

pub async fn cancel(pool: &PgPool, owner: Uuid, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM imports WHERE id = $1 AND owner = $2 AND status = 'pending'")
        .bind(id)
        .bind(owner)
        .execute(pool)
        .await?;
    Ok(())
}

fn env_ids() -> impl FnMut() -> Uuid {
    Uuid::new_v4
}

/// Convert a staged file into a trip with id `trip_id`.
pub fn convert(kind: Kind, raw: &str, trip_id: Uuid) -> Result<Built, Refused> {
    let mut new_id = env_ids();
    let zone_ok = |z: &str| clock::zone(z).is_some();
    let env = Env { new_id: &mut new_id, zone_ok: &zone_ok };
    match kind {
        Kind::V1 => tabidachi_core::import_v1::convert(raw, trip_id, env),
        Kind::V2 => {
            let doc: Document =
                serde_json::from_str(raw).map_err(|e| Refused(format!("This trip file does not read ({e}).")))?;
            doc.build(trip_id, env)
        }
    }
}

/// The id a v2 file names, for "Import as a copy" or "Replace".
pub fn document_id(raw: &str) -> Option<Uuid> {
    serde_json::from_str::<serde_json::Value>(raw).ok()?.get("id")?.as_str()?.parse().ok()
}

/// Whose a trip id is: None when free.
pub async fn trip_owner(pool: &PgPool, id: Uuid) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar("SELECT owner FROM trips WHERE id = $1").bind(id).fetch_optional(pool).await
}

#[derive(Debug, Clone, Copy)]
pub enum Target {
    /// A new trip under the built trip's id.
    New,
    /// Everything in the trip with the built trip's id is replaced.
    Replace,
}

/// Write a built trip: its places, rows, sealed values and extras, one
/// transaction, journaled as `actor`. With `import`, the staged file is
/// marked done and kept with the trip.
pub async fn insert(
    pool: &PgPool,
    secrets: &Secrets,
    owner: Uuid,
    mut built: Built,
    target: Target,
    actor: &str,
    import: Option<Uuid>,
) -> Result<Uuid, ChangeError> {
    let id = built.trip.id;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 7))").bind(id).execute(&mut *tx).await?;
    match target {
        Target::New => {
            sqlx::query("INSERT INTO trips (id, owner, title, start_date) VALUES ($1, $2, $3, $4)")
                .bind(id)
                .bind(owner)
                .bind(&built.trip.title)
                .bind(built.trip.start_date.map(|d| d.to_sqlx()))
                .execute(&mut *tx)
                .await?;
        }
        Target::Replace => {
            let mine: Option<Uuid> = sqlx::query_scalar("SELECT id FROM trips WHERE id = $1 AND owner = $2")
                .bind(id)
                .bind(owner)
                .fetch_optional(&mut *tx)
                .await?;
            if mine.is_none() {
                return Err(ChangeError::NotFound);
            }
            for table in ["private_values", "extras", "items", "days", "stops"] {
                sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE trip = $1")))
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }

    // Places: an OSM object the person already has is reused.
    for p in built.places.clone() {
        if p.osm_id != 0 {
            let have: Option<Uuid> =
                sqlx::query_scalar("SELECT id FROM places WHERE owner = $1 AND osm_type = $2 AND osm_id = $3")
                    .bind(owner)
                    .bind(&p.osm_type)
                    .bind(p.osm_id)
                    .fetch_optional(&mut *tx)
                    .await?;
            if let Some(h) = have {
                built.replace_place(p.id, h);
                continue;
            }
        }
        sqlx::query(
            "INSERT INTO places (id, owner, name, area, country, address, lat, lon, osm_type, osm_id, tz) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(p.id)
        .bind(owner)
        .bind(&p.name)
        .bind(&p.area)
        .bind(&p.country)
        .bind(&p.address)
        .bind(p.lat)
        .bind(p.lon)
        .bind(&p.osm_type)
        .bind(p.osm_id)
        .bind(p.tz.clone().or_else(|| geo::zone_at(p.lat, p.lon)))
        .execute(&mut *tx)
        .await?;
    }

    let before = trips::load(&mut tx, id).await?.ok_or(ChangeError::NotFound)?;
    let diff = ops::diff(&before, &built.trip);
    trips::write_built(&mut tx, owner, &built.trip, &diff).await?;
    let writes: Vec<PrivateWrite> = built
        .private
        .iter()
        .map(|p| PrivateWrite::Set {
            id: Uuid::new_v4(),
            owner: p.owner.into(),
            class: p.class,
            label: p.label.clone(),
            value: p.value.clone(),
        })
        .collect();
    trips::write_private_in(&mut tx, secrets, &built.trip, &writes).await?;
    write_extras(&mut tx, id, &built.phrasebooks).await?;

    let journal = trips::journal_of(&built.ops, &writes);
    sqlx::query("INSERT INTO trip_changes (trip, user_id, actor, ops) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(owner)
        .bind(actor)
        .bind(sqlx::types::Json(journal))
        .execute(&mut *tx)
        .await?;
    if let Some(imp) = import {
        // The report stays readable; the suggested values do not stay in it.
        let mut report = built.report.clone();
        report.suggestions.clear();
        sqlx::query(
            "UPDATE imports SET status = 'done', trip = $3, report = $4, expires_at = NULL \
             WHERE id = $1 AND owner = $2 AND status = 'pending'",
        )
        .bind(imp)
        .bind(owner)
        .bind(id)
        .bind(sqlx::types::Json(report))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(id)
}

async fn write_extras(conn: &mut PgConnection, trip: Uuid, books: &[Phrasebook]) -> Result<(), sqlx::Error> {
    for (n, b) in books.iter().enumerate() {
        sqlx::query("INSERT INTO extras (id, trip, kind, sort, body) VALUES ($1, $2, 'phrasebook', $3, $4)")
            .bind(Uuid::new_v4())
            .bind(trip)
            .bind(n as i32)
            .bind(sqlx::types::Json(b))
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// A trip's phrasebooks, in order. Bodies that no longer validate are
/// skipped rather than shown half-read.
pub async fn phrasebooks(pool: &PgPool, trip: Uuid) -> Result<Vec<Phrasebook>, sqlx::Error> {
    let rows: Vec<sqlx::types::Json<serde_json::Value>> =
        sqlx::query_scalar("SELECT body FROM extras WHERE trip = $1 AND kind = 'phrasebook' ORDER BY sort, id")
            .bind(trip)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .filter_map(|j| serde_json::from_value::<Phrasebook>(j.0).ok())
        .filter_map(|b| b.cleaned().0)
        .collect())
}

/// A place row as the document reads it.
type PlaceRow = (Uuid, String, String, String, String, f64, f64, String, i64, Option<String>);

/// The trip as a document. `classes` names the private classes to
/// include: None leaves private values out (and says so in the file).
pub async fn document(
    pool: &PgPool,
    secrets: &Secrets,
    trip: &tabidachi_core::trip::Trip,
    owner: Uuid,
    classes: Option<&[Class]>,
) -> Result<Document, sqlx::Error> {
    let ids = document::places_used(trip);
    let rows: Vec<PlaceRow> = sqlx::query_as(
        "SELECT id, name, area, country, address, lat, lon, osm_type, osm_id, tz FROM places \
         WHERE owner = $1 AND id = ANY($2) ORDER BY name, id",
    )
    .bind(owner)
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    let places = rows
        .into_iter()
        .map(|(id, name, area, country, address, lat, lon, osm_type, osm_id, tz)| DocPlace {
            id,
            name,
            area,
            country,
            address,
            lat,
            lon,
            osm_type,
            osm_id,
            tz,
        })
        .collect();
    let covers: HashMap<Uuid, DocCover> = trips::covers(pool, trip.id)
        .await?
        .into_iter()
        .map(|(stop, c)| {
            (
                stop,
                DocCover {
                    image: Some(c.image),
                    source: c.source,
                    source_url: c.source_url,
                    author: c.author,
                    license: c.license,
                },
            )
        })
        .collect();
    let private = match classes {
        None => None,
        Some(cl) => Some(
            trips::opened(pool, secrets, trip.id)
                .await?
                .into_iter()
                .filter(|p| cl.contains(&p.class))
                .map(|p| DocPrivate {
                    owner: owner_of(trip, p.owner_id),
                    class: p.class,
                    label: p.label,
                    value: p.value,
                })
                .collect(),
        ),
    };
    Ok(Document::from_trip(
        trip,
        Extras { places, covers: &covers, phrasebooks: phrasebooks(pool, trip.id).await?, private },
    ))
}

fn owner_of(t: &tabidachi_core::trip::Trip, id: Uuid) -> private::Owner {
    if t.stop(id).is_some() {
        private::Owner::Stop(id)
    } else if t.item(id).is_some() {
        private::Owner::Item(id)
    } else {
        private::Owner::Trip
    }
}

impl From<private::Owner> for Owner {
    fn from(o: private::Owner) -> Self {
        match o {
            private::Owner::Trip => Owner::Trip,
            private::Owner::Stop(id) => Owner::Stop(id),
            private::Owner::Item(id) => Owner::Item(id),
        }
    }
}

/// "kansai-in-spring-2027-04-01.json"
pub fn file_name(t: &tabidachi_core::trip::Trip) -> String {
    let mut slug = String::new();
    for c in t.title.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    let slug = if slug.is_empty() { "trip" } else { slug };
    let slug: String = slug.chars().take(60).collect();
    match t.start_date {
        Some(d) => format!("{slug}-{d}.json"),
        None => format!("{slug}.json"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_told_apart_by_shape() {
        assert_eq!(sniff(r#"{"format":"tabidachi-trip","version":2}"#).unwrap(), Kind::V2);
        assert_eq!(sniff(r#"{"title":"x","legs":[]}"#).unwrap(), Kind::V1);
        assert!(sniff(r#"{"title":"x"}"#).unwrap_err().0.contains("neither"));
        assert!(sniff("<html>").unwrap_err().0.contains("not JSON"));
    }

    #[test]
    fn file_names_are_plain() {
        let mut t = tabidachi_core::trip::Trip {
            id: Uuid::nil(),
            title: "Kansai in spring!".into(),
            start_date: "2027-04-01".parse().ok(),
            ..Default::default()
        };
        assert_eq!(file_name(&t), "kansai-in-spring-2027-04-01.json");
        t.title = "東京".into();
        t.start_date = None;
        assert_eq!(file_name(&t), "trip.json");
    }
}

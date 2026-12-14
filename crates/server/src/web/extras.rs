//! The trip's read-only extras: phrasebooks, on the trip page, the share
//! view and paper.

use tabidachi_core::extras::Phrasebook;
use uuid::Uuid;

use crate::AppState;
use crate::error::Error;
use crate::exchange;

pub struct PhraseView {
    pub english: String,
    pub local: String,
    pub pronunciation: String,
    pub notes: String,
}

pub struct BookView {
    pub language: String,
    pub count: usize,
    pub groups: Vec<(String, Vec<PhraseView>)>,
}

impl BookView {
    pub fn from(b: &Phrasebook) -> Self {
        let groups = b
            .grouped()
            .into_iter()
            .map(|(cat, phrases)| {
                let rows = phrases
                    .into_iter()
                    .map(|p| PhraseView {
                        english: p.english.clone(),
                        local: p.local.clone(),
                        pronunciation: p.pronunciation.clone(),
                        notes: p.notes.clone(),
                    })
                    .collect();
                (cat, rows)
            })
            .collect();
        BookView { language: b.language.clone(), count: b.phrases.len(), groups }
    }
}

pub async fn books(st: &AppState, trip: Uuid) -> Result<Vec<BookView>, Error> {
    Ok(exchange::phrasebooks(&st.pool, trip).await?.iter().map(BookView::from).collect())
}

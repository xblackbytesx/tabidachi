//! Settings, Agents: bring your own (a model endpoint or a Hermes agent),
//! with declared facts; and the traveler profile.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Response};
use tabidachi_core::private::Class;
use tabidachi_core::traveler::{Budget, INTERESTS, Pace, Traveler};
use uuid::Uuid;

use super::session::WebUser;
use super::{Nav, go, html};
use crate::AppState;
use crate::desk::agents::{self, Agent, Draft, Kind};
use crate::desk::{self, Checked};
use crate::error::{Error, escape};
use crate::trips::ChangeError;

type Page = Result<Response, Error>;
type Fields = Vec<(String, String)>;

fn field<'a>(f: &'a Fields, name: &str) -> &'a str {
    f.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or("")
}

fn has(f: &Fields, name: &str) -> bool {
    f.iter().any(|(k, _)| k == name)
}

pub struct Choice {
    pub value: &'static str,
    pub label: &'static str,
    pub checked: bool,
}

#[derive(Template)]
#[template(path = "agent.html")]
struct AgentPage {
    nav: Option<Nav>,
    id: Option<Uuid>,
    name: String,
    kinds: Vec<Choice>,
    base_url: String,
    model: String,
    has_key: bool,
    local: bool,
    web: bool,
    /// New agents start on the defaults for where they run.
    new: bool,
    classes: Vec<Choice>,
    is_default: bool,
    warning: &'static str,
    /// The address placeholder (templates hold no URLs, `ui_rules`).
    example: &'static str,
}

const EXAMPLE: &str = "http://llama.lan:8080/v1";

fn kinds(k: Kind) -> Vec<Choice> {
    [Kind::OpenAi, Kind::Hermes]
        .into_iter()
        .map(|x| Choice { value: x.as_str(), label: x.label(), checked: x == k })
        .collect()
}

fn class_choices(on: &[Class]) -> Vec<Choice> {
    Class::ALL.iter().map(|c| Choice { value: c.as_str(), label: c.label(), checked: on.contains(c) }).collect()
}

const NEW_WARNING: &str = "An agent that calls tools or reaches the web can leak whatever it was shown, local or not. \
     Tabidachi checks its own tools' arguments for private values; it cannot see a Hermes agent's own tools.";

pub async fn new_page(user: WebUser) -> Page {
    html(AgentPage {
        nav: Some(Nav::new(&user.account, "settings")),
        id: None,
        name: String::new(),
        kinds: kinds(Kind::OpenAi),
        base_url: String::new(),
        model: String::new(),
        has_key: false,
        local: true,
        web: false,
        new: true,
        classes: class_choices(&[]),
        is_default: false,
        warning: NEW_WARNING,
        example: EXAMPLE,
    })
}

pub async fn edit_page(State(st): State<AppState>, user: WebUser, Path(id): Path<Uuid>) -> Page {
    let a = agents::get(&st.pool, user.account.id, id).await?.ok_or(Error::NotFound)?;
    html(AgentPage {
        nav: Some(Nav::new(&user.account, "settings")),
        id: Some(a.id),
        name: a.name.clone(),
        kinds: kinds(a.kind),
        base_url: a.base_url.clone(),
        model: a.model.clone(),
        has_key: a.has_key,
        local: a.local,
        web: a.web,
        new: false,
        classes: class_choices(&a.classes),
        is_default: a.is_default,
        warning: a.warning(),
        example: EXAMPLE,
    })
}

fn draft(f: &Fields) -> Result<Draft, Error> {
    let kind = Kind::parse(field(f, "kind")).ok_or_else(|| Error::bad("Pick the kind of agent."))?;
    let local = match field(f, "location") {
        "local" => true,
        "cloud" => false,
        _ => return Err(Error::bad("Say where the agent runs.")),
    };
    let classes = if field(f, "sees") == "defaults" {
        agents::default_classes(kind, local)
    } else {
        Class::ALL.iter().copied().filter(|c| has(f, &format!("class_{}", c.as_str()))).collect()
    };
    let key = if has(f, "remove_key") {
        Some(String::new())
    } else {
        Some(field(f, "key").to_string()).filter(|k| !k.trim().is_empty())
    };
    Ok(Draft {
        name: field(f, "name").to_string(),
        kind,
        base_url: field(f, "base_url").to_string(),
        model: field(f, "model").to_string(),
        key,
        local,
        web: has(f, "web"),
        classes,
        is_default: has(f, "is_default"),
    })
}

fn refused(e: ChangeError) -> Error {
    match e {
        ChangeError::Refused(m) => Error::BadRequest(m),
        ChangeError::Db(e) => Error::Db(e),
        _ => Error::NotFound,
    }
}

pub async fn create(State(st): State<AppState>, user: WebUser, headers: HeaderMap, Form(f): Form<Fields>) -> Page {
    let d = draft(&f)?;
    agents::save(&st.pool, &st.secrets, user.account.id, None, &d).await.map_err(refused)?;
    Ok(go(&headers, "/settings?saved=agent#agents-title"))
}

pub async fn update(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<Fields>,
) -> Page {
    let d = draft(&f)?;
    agents::save(&st.pool, &st.secrets, user.account.id, Some(id), &d).await.map_err(refused)?;
    Ok(go(&headers, "/settings?saved=agent#agents-title"))
}

pub async fn remove(State(st): State<AppState>, user: WebUser, headers: HeaderMap, Path(id): Path<Uuid>) -> Page {
    if !agents::remove(&st.pool, user.account.id, id).await? {
        return Err(Error::NotFound);
    }
    Ok(go(&headers, "/settings?saved=agent-removed#agents-title"))
}

/// Check connection: the form's address and key (the stored key when the
/// field is empty), answered in place. Changes nothing.
pub async fn check(State(st): State<AppState>, user: WebUser, Form(f): Form<Fields>) -> Page {
    let kind = Kind::parse(field(&f, "kind")).ok_or_else(|| Error::bad("Pick the kind of agent."))?;
    let base = agents::clean_url(field(&f, "base_url")).map_err(Error::BadRequest)?;
    let mut key = Some(field(&f, "key").trim().to_string()).filter(|k| !k.is_empty());
    if key.is_none()
        && !has(&f, "remove_key")
        && let Ok(id) = field(&f, "id").parse::<Uuid>()
    {
        key = agents::key(&st.pool, &st.secrets, user.account.id, id).await?;
    }
    let body = match desk::check(&st.desk.client, kind, &base, key.as_deref()).await {
        Ok(Checked::Models(m)) if m.is_empty() => {
            "<p class=\"notice notice-ok\" role=\"status\">Connected. The endpoint lists no models; type the model's name.</p>".to_string()
        }
        Ok(Checked::Models(m)) => {
            let shown: Vec<String> = m.iter().take(12).map(|x| escape(x)).collect();
            let more = if m.len() > 12 { format!(" and {} more", m.len() - 12) } else { String::new() };
            let options: String = m.iter().map(|x| format!("<option value=\"{}\"></option>", escape(x))).collect();
            format!(
                "<p class=\"notice notice-ok\" role=\"status\">Connected. Models: {}{more}.</p>\
                 <datalist id=\"agent-models\" hx-swap-oob=\"true\">{options}</datalist>",
                shown.join(", ")
            )
        }
        Ok(Checked::Hermes(line)) => format!("<p class=\"notice notice-ok\" role=\"status\">{}</p>", escape(&line)),
        Err(e) => format!("<p class=\"notice notice-error\" role=\"alert\">{}</p>", escape(&e)),
    };
    Ok(Html(body).into_response())
}

/// For the Settings page.
pub struct AgentRow {
    pub id: Uuid,
    pub name: String,
    pub kind: &'static str,
    pub facts: String,
    pub is_default: bool,
}

pub fn rows(list: &[Agent]) -> Vec<AgentRow> {
    list.iter()
        .map(|a| AgentRow {
            id: a.id,
            name: a.name.clone(),
            kind: a.kind.label(),
            facts: a.facts(),
            is_default: a.is_default,
        })
        .collect()
}

/// The traveler profile part of the Settings page.
pub struct ProfileView {
    pub interests: Vec<(String, bool)>,
    /// Interests of your own, comma separated.
    pub own: String,
    pub paces: Vec<Choice>,
    pub budgets: Vec<Choice>,
    pub mobility: String,
    pub food: String,
}

pub fn profile_view(t: &Traveler) -> ProfileView {
    let fixed: Vec<String> = INTERESTS.iter().map(|s| s.to_string()).collect();
    ProfileView {
        interests: fixed.iter().map(|i| (i.clone(), t.interests.iter().any(|x| x.eq_ignore_ascii_case(i)))).collect(),
        own: t
            .interests
            .iter()
            .filter(|x| !fixed.iter().any(|i| i.eq_ignore_ascii_case(x)))
            .cloned()
            .collect::<Vec<_>>()
            .join(", "),
        paces: Pace::ALL
            .iter()
            .map(|p| Choice { value: p.as_str(), label: p.label(), checked: t.pace == Some(*p) })
            .collect(),
        budgets: Budget::ALL
            .iter()
            .map(|b| Choice { value: b.as_str(), label: b.label(), checked: t.budget == Some(*b) })
            .collect(),
        mobility: t.mobility.clone(),
        food: t.food.clone(),
    }
}

pub async fn save_traveler(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Form(f): Form<Fields>,
) -> Page {
    let mut interests: Vec<String> = f.iter().filter(|(k, _)| k == "interest").map(|(_, v)| v.clone()).collect();
    interests.extend(field(&f, "own").split(',').map(str::to_string));
    let t = Traveler {
        interests,
        pace: Pace::parse(field(&f, "pace")),
        budget: Budget::parse(field(&f, "budget")),
        mobility: field(&f, "mobility").to_string(),
        food: field(&f, "food").to_string(),
    };
    agents::traveler::save(&st.pool, user.account.id, t).await?;
    Ok(go(&headers, "/settings?saved=traveler#traveler-title"))
}

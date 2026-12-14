//! The tripwire (AGENTS.md, "Privacy"): every private value of the trip,
//! normalized, checked against every argument of every Tabidachi tool call
//! before it runs, whatever the agent's profile. A hard guarantee for
//! Tabidachi's own tools and nothing more.

use serde_json::Value;

use super::Private;
use crate::private::Class;

/// Values shorter than this after normalizing would match nearly anything,
/// so they are not checked (and the agent settings say so).
pub const MIN_CHECKED: usize = 4;

/// Lowercase letters and digits only: "X7K-2 9q" and "x7k29Q" are one value.
pub fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[derive(Debug, Clone, Default)]
pub struct Tripwire {
    values: Vec<(Class, String)>,
    /// Values too short to check.
    pub unchecked: usize,
}

impl Tripwire {
    pub fn new(private: &[Private]) -> Tripwire {
        let mut t = Tripwire::default();
        for p in private {
            let n = normalize(&p.value);
            if n.chars().count() < MIN_CHECKED {
                t.unchecked += 1;
            } else if !t.values.iter().any(|(_, v)| *v == n) {
                t.values.push((p.class, n));
            }
        }
        t
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The class of the first private value found in this text, as it is
    /// and percent-decoded (a value inside a web address).
    pub fn check_text(&self, text: &str) -> Option<Class> {
        let plain = normalize(text);
        let decoded = normalize(&percent_decoded(text));
        self.values.iter().find(|(_, v)| plain.contains(v.as_str()) || decoded.contains(v.as_str())).map(|(c, _)| *c)
    }

    /// Every string in the arguments, keys included, each on its own; and
    /// the values run together, so a value split over two fields is found.
    pub fn check(&self, args: &Value) -> Option<Class> {
        let mut all = String::new();
        let mut found = None;
        walk(args, &mut |s, key| {
            if found.is_none() {
                found = self.check_text(s);
            }
            if !key {
                all.push_str(s);
            }
        });
        found.or_else(|| self.check_text(&all))
    }
}

/// `%20` and `+` as spaces, any other escape decoded; bad escapes kept.
fn percent_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut k = 0;
    while k < b.len() {
        match b[k] {
            b'%' if k + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[k + 1..k + 3]).unwrap_or("zz"), 16) {
                    Ok(x) => {
                        out.push(x);
                        k += 3;
                        continue;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        k += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn walk(v: &Value, f: &mut dyn FnMut(&str, bool)) {
    match v {
        Value::String(s) => f(s, false),
        Value::Number(n) => f(&n.to_string(), false),
        Value::Array(a) => a.iter().for_each(|x| walk(x, f)),
        Value::Object(o) => o.iter().for_each(|(k, x)| {
            f(k, true);
            walk(x, f)
        }),
        Value::Bool(_) | Value::Null => {}
    }
}

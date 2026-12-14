//! Account rules: email shape, password length, display names, themes.

pub const MIN_PASSWORD: usize = 10;
pub const MAX_PASSWORD_BYTES: usize = 1024;
pub const MAX_NAME: usize = 60;

/// Lower-cased and trimmed, or an explanation. Not RFC parsing: just enough
/// to catch a typo before it becomes a login.
pub fn normalize_email(email: &str) -> Result<String, &'static str> {
    let e = email.trim().to_lowercase();
    let ok = e.len() <= 254
        && e.split_once('@').is_some_and(|(l, d)| !l.is_empty() && d.contains('.') && !d.starts_with('.'))
        && !e.chars().any(char::is_whitespace);
    if ok { Ok(e) } else { Err("That is not an email address.") }
}

pub fn check_password(password: &str) -> Result<(), &'static str> {
    if password.chars().count() < MIN_PASSWORD {
        return Err("Use at least 10 characters.");
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err("That password is too long.");
    }
    Ok(())
}

/// Trimmed and cut to [`MAX_NAME`] characters.
pub fn clean_name(name: &str) -> String {
    name.trim().chars().take(MAX_NAME).collect()
}

/// The look someone picked under Settings. `System` follows the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    System,
    Dark,
    Light,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Dark, Theme::Light];

    /// Unknown values read as `System`: the column is checked, so this only
    /// matters for a hand-edited row.
    pub fn parse(s: &str) -> Theme {
        match s {
            "dark" => Theme::Dark,
            "light" => Theme::Light,
            _ => Theme::System,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "Follow the device",
            Theme::Dark => "Dark",
            Theme::Light => "Light",
        }
    }

    /// The `data-theme` attribute on `<html>`: none for `System`, so the
    /// stylesheet's `prefers-color-scheme` decides.
    pub fn attr(self) -> Option<&'static str> {
        match self {
            Theme::System => None,
            Theme::Dark => Some("dark"),
            Theme::Light => Some("light"),
        }
    }
}

/// A name's first letter or digit, upper case, for an avatar.
pub fn initial(name: &str) -> String {
    name.chars().find(|c| c.is_alphanumeric()).map_or("?".into(), |c| c.to_uppercase().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails_are_normalized_and_checked() {
        assert_eq!(normalize_email("  Me@Example.COM ").unwrap(), "me@example.com");
        for bad in ["me", "@example.com", "me@example", "me@.com", "m e@example.com", ""] {
            assert!(normalize_email(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn passwords_need_ten_characters() {
        assert!(check_password("123456789").is_err());
        assert!(check_password("1234567890").is_ok());
        assert!(check_password("éééééééééé").is_ok(), "characters, not bytes");
        assert!(check_password(&"x".repeat(1025)).is_err());
    }

    #[test]
    fn names_are_trimmed_and_capped() {
        assert_eq!(clean_name("  Ada  "), "Ada");
        assert_eq!(clean_name(&"é".repeat(80)).chars().count(), MAX_NAME);
    }

    #[test]
    fn themes_round_trip_and_system_has_no_attribute() {
        for t in Theme::ALL {
            assert_eq!(Theme::parse(t.as_str()), t);
        }
        assert_eq!(Theme::parse("neon"), Theme::System);
        assert_eq!(Theme::System.attr(), None);
        assert_eq!(Theme::Light.attr(), Some("light"));
    }

    #[test]
    fn initials() {
        assert_eq!(initial("ada lovelace"), "A");
        assert_eq!(initial("  42"), "4");
        assert_eq!(initial(""), "?");
    }
}

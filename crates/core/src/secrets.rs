//! The shape of every secret Tabidachi hands out: a prefix naming its kind,
//! then 32 random bytes as unpadded base64url (43 characters). Stored only as
//! SHA-256, shown once.
//!
//! The shape check runs before any hashing or lookup, so garbage in a cookie
//! or a link costs nothing.

/// One-time invite links.
pub const INVITE_PREFIX: &str = "tbi_";
/// Browser session cookies.
pub const SESSION_PREFIX: &str = "tbs_";
/// Share links to one trip, read-only.
pub const SHARE_PREFIX: &str = "tbv_";
/// Bearer tokens for the read-only API.
pub const API_PREFIX: &str = "tbt_";

/// Length of the random part: 32 bytes, base64url without padding.
pub const BODY_LEN: usize = 43;

/// Whether `s` is `prefix` followed by exactly [`BODY_LEN`] base64url chars.
pub fn is_shaped(s: &str, prefix: &str) -> bool {
    s.strip_prefix(prefix).is_some_and(|body| {
        body.len() == BODY_LEN && body.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_is_prefix_plus_43_base64url_chars() {
        let ok = format!("{SESSION_PREFIX}{}", "A".repeat(BODY_LEN));
        assert!(is_shaped(&ok, SESSION_PREFIX));
        assert!(!is_shaped(&ok, INVITE_PREFIX), "the prefix names the kind");
        assert!(!is_shaped(&format!("{ok}x"), SESSION_PREFIX), "too long");
        assert!(!is_shaped(&format!("{SESSION_PREFIX}{}", "A".repeat(BODY_LEN - 1)), SESSION_PREFIX));
        assert!(!is_shaped(&format!("{SESSION_PREFIX}{}=", "A".repeat(BODY_LEN - 1)), SESSION_PREFIX), "no padding");
        assert!(!is_shaped(&format!("{SESSION_PREFIX}{}+", "A".repeat(BODY_LEN - 1)), SESSION_PREFIX), "url-safe only");
        assert!(!is_shaped("", SESSION_PREFIX));
    }
}

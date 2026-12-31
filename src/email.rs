//! Validated email address newtype with masking and hashing helpers.

use crate::error::ParseError;
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;
use std::str::FromStr;

const MAX_EMAIL_LEN: usize = 254;
const MAX_LOCAL_LEN: usize = 64;
const MAX_LABEL_LEN: usize = 63;

/// A validated, lowercased email address.
///
/// `Debug` prints the masked form via [`Email::mask`] to avoid leaking PII into
/// debug logs. Use [`Display`](fmt::Display) or [`AsRef::as_ref`] when the raw
/// email address is explicitly needed.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Email(String);

impl Email {
    /// Parses, validates, and normalizes (trims and lowercases) an email address.
    ///
    /// # Errors
    /// Returns [`ParseError`] if `email` is empty, exceeds RFC 5321 length limits,
    /// or has an invalid local or domain part.
    pub fn parse(email: &str) -> Result<Self, ParseError> {
        let email = email.trim();
        if email.is_empty() {
            return Err(ParseError::new("an email cannot be empty"));
        }

        if email.len() > MAX_EMAIL_LEN {
            return Err(ParseError::new(
                "an email cannot exceed 254 characters",
            ));
        }

        if !email
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphanumeric())
        {
            return Err(ParseError::new(
                "an email can only start with a letter or a number",
            ));
        }

        let Some((local, domain)) = email.split_once('@') else {
            return Err(ParseError::new(
                "the email does not contain a valid [domain] part",
            ));
        };

        if domain.contains('@') {
            return Err(ParseError::new(format!("{email} is not a valid email")));
        }

        if !is_valid_local(local) {
            return Err(ParseError::new(format!("{email} is not a valid email")));
        }

        if !is_valid_domain(domain) {
            return Err(ParseError::new(
                "the email does not contain a valid [domain] part",
            ));
        }

        Ok(Self(email.to_ascii_lowercase()))
    }

    /// Constructs an [`Email`] without running full validation, normalizing
    /// whitespace and ASCII case.
    ///
    /// Only use this when the value is already known to come from a trusted,
    /// pre-validated source (such as a database column).
    #[must_use]
    pub fn parse_unsafe(email: String) -> Self {
        Self(email.trim().to_lowercase())
    }

    /// Returns a privacy-preserving masked representation of the email address,
    /// keeping only the first character of the local part, the first character
    /// of the domain, and the final TLD label (e.g. `john.doe@gmail.com` becomes
    /// `j***@g***.com`).
    ///
    /// Fails closed to `"***"` if the inner value is malformed.
    #[must_use]
    pub fn mask(&self) -> String {
        let Some((local, domain)) = self.0.split_once('@') else {
            return "***".to_string();
        };

        if local.is_empty() || domain.is_empty() || domain.contains('@') {
            return "***".to_string();
        }

        let Some(local_first) = local.chars().next() else {
            return "***".to_string();
        };
        let local_masked = format!("{local_first}***");

        let domain_masked = match domain.rsplit_once('.') {
            Some((host, tld)) if !host.is_empty() && !tld.is_empty() => {
                let host_first = host.chars().next().unwrap_or('*');
                format!("{host_first}***.{tld}")
            }
            _ => {
                let domain_first = domain.chars().next().unwrap_or('*');
                format!("{domain_first}***")
            }
        };

        format!("{local_masked}@{domain_masked}")
    }

    /// Returns the hex-encoded BLAKE3 digest of the lowercased email address.
    #[must_use]
    pub fn hash(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(self.0.to_lowercase().as_bytes());
        hasher.finalize().to_string()
    }
}

fn is_valid_local(local: &str) -> bool {
    if local.is_empty() || local.len() > MAX_LOCAL_LEN {
        return false;
    }

    if local.ends_with('.') || local.contains("..") {
        return false;
    }

    local
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-'))
}

fn is_valid_domain(domain: &str) -> bool {
    if domain.is_empty() || !domain.contains('.') {
        return false;
    }

    let mut labels = domain.split('.');
    let mut last_label = "";

    for label in &mut labels {
        if !is_valid_domain_label(label) {
            return false;
        }
        last_label = label;
    }

    is_valid_tld(last_label)
}

fn is_valid_domain_label(label: &str) -> bool {
    if label.is_empty() || label.len() > MAX_LABEL_LEN {
        return false;
    }

    let bytes = label.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return false;
    }

    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
}

fn is_valid_tld(tld: &str) -> bool {
    if tld.len() < 2 {
        return false;
    }

    if tld.bytes().all(|b| b.is_ascii_alphabetic()) {
        return true;
    }

    // Allow valid punycode TLDs such as `xn--p1ai`.
    if let Some(rest) = tld
        .strip_prefix("xn--")
        .or_else(|| tld.strip_prefix("XN--"))
    {
        return rest.len() >= 2
            && !rest.ends_with('-')
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    }

    false
}

impl AsRef<str> for Email {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for Email {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Email {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Email").field(&self.mask()).finish()
    }
}

impl FromStr for Email {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl<'de> Deserialize<'de> for Email {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct EmailVisitor;

        impl serde::de::Visitor<'_> for EmailVisitor {
            type Value = Email;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a valid email address string")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Email::parse(value).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(EmailVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::Email;
    use fake::Fake;
    use fake::faker::internet::en::SafeEmail;
    use quickcheck::{Arbitrary, Gen};
    use std::collections::HashSet;

    #[derive(Debug, Clone)]
    struct ValidEmailFixture(pub String);

    impl Arbitrary for ValidEmailFixture {
        fn arbitrary(_g: &mut Gen) -> ValidEmailFixture {
            let email = SafeEmail().fake();
            Self(email)
        }
    }

    #[test]
    fn empty_string_is_rejected() {
        assert!(Email::parse("").is_err());
        assert!(Email::parse("   ").is_err());
    }

    #[test]
    fn email_missing_at_symbol_is_rejected() {
        assert!(Email::parse("jimmieomlovelldomain.com").is_err());
    }

    #[test]
    fn email_missing_domain_is_rejected() {
        for email in ["jimmielovell@domaincom", "jimmielovell"] {
            assert!(Email::parse(email).is_err(), "{email} should fail");
        }
    }

    #[test]
    fn email_missing_local_part_is_rejected() {
        assert!(Email::parse("@domains.com").is_err());
    }

    #[test]
    fn email_not_starting_with_alphanumeric_is_rejected() {
        let test_cases = [
            "!jimmielovell@domains.com",
            "@jimmielovell@domains.com",
            "#jimmielovell@domains.com",
            "$jimmielovell@domains.com",
            "%jimmielovell@domains.com",
            "^jimmielovell@domains.com",
            "&jimmielovell@domains.com",
            "*jimmielovell@domains.com",
            "(jimmielovell@domains.com",
            ")jimmielovell@domains.com",
            "_jimmielovell@domains.com",
            "+jimmielovell@domains.com",
            "~jimmielovell@domains.com",
            "`jimmielovell@domains.com",
        ];

        for email in test_cases {
            assert!(Email::parse(email).is_err(), "{email} should fail");
        }
    }

    #[test]
    fn non_ascii_leading_character_does_not_panic() {
        for email in [
            "é@example.com",
            "üser@example.com",
            "☃@example.com",
            "用户@example.com",
            "😀@example.com",
        ] {
            assert!(Email::parse(email).is_err(), "{email} should fail cleanly");
        }
    }

    #[test]
    fn email_starting_with_zero_is_accepted() {
        let parsed = Email::parse("007@example.com").unwrap();
        assert_eq!(parsed.as_ref(), "007@example.com");

        let zero = Email::parse("0@example.com").unwrap();
        assert_eq!(zero.as_ref(), "0@example.com");
    }

    #[test]
    fn malformed_dots_and_hyphens_are_rejected() {
        for email in [
            "a..b@example.com",
            "a.@example.com",
            "a@..com",
            "a@.com",
            "a@-example.com",
            "a@example-.com",
            "a@example.com.",
            "a@b@example.com",
        ] {
            assert!(Email::parse(email).is_err(), "{email} should fail");
        }
    }

    #[test]
    fn punycode_tld_is_accepted() {
        let parsed = Email::parse("User@Example.xn--p1ai").unwrap();
        assert_eq!(parsed.as_ref(), "user@example.xn--p1ai");
    }

    #[test]
    fn serde_deserialize_validates_and_normalizes() {
        let parsed: Email = serde_json::from_str("\"Alice@Example.COM\"").unwrap();
        assert_eq!(parsed, Email::parse("alice@example.com").unwrap());

        assert!(serde_json::from_str::<Email>("\"not-an-email\"").is_err());
        assert!(serde_json::from_str::<Email>("\"\"").is_err());
        assert!(serde_json::from_str::<Email>("\"é@example.com\"").is_err());
    }

    #[test]
    fn parse_unsafe_normalizes_case_and_whitespace() {
        let a = Email::parse_unsafe("  Alice@Example.COM ".to_string());
        let b = Email::parse("alice@example.com").unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn email_is_masked_correctly() {
        let email1 = Email::parse("john.doe@gmail.com").unwrap();
        assert_eq!(email1.mask(), "j***@g***.com");

        let email2 = Email::parse("admin@mail.company.com").unwrap();
        assert_eq!(email2.mask(), "a***@m***.com");

        let email3 = Email::parse("admin@yahoo.co.uk").unwrap();
        assert_eq!(email3.mask(), "a***@y***.uk");

        let email4 = Email::parse("a@b.com").unwrap();
        assert_eq!(email4.mask(), "a***@b***.com");

        // Malformed unsafe values must fail closed and never leak plaintext.
        let malformed = Email::parse_unsafe("not-an-email".to_string());
        assert_eq!(malformed.mask(), "***");

        let no_dot = Email::parse_unsafe("user@localhost".to_string());
        assert_eq!(no_dot.mask(), "u***@l***");
    }

    #[test]
    fn debug_redacts_email_address() {
        let email = Email::parse("secret.user@company.com").unwrap();
        let debug_str = format!("{email:?}");
        assert!(!debug_str.contains("secret.user"));
        assert!(!debug_str.contains("company"));
        assert!(debug_str.contains("s***@c***.com"));
    }

    #[test]
    fn hash_is_deterministic_and_case_insensitive() {
        let lower = Email::parse("alice@example.com").unwrap();
        let upper = Email::parse("ALICE@EXAMPLE.COM").unwrap();
        assert_eq!(lower.hash(), upper.hash());
        assert_eq!(lower.hash(), blake3::hash(b"alice@example.com").to_string());
    }

    #[test]
    fn display_from_str_and_hash_set_work() {
        let email: Email = "User@Example.com".parse().unwrap();
        assert_eq!(email.to_string(), "user@example.com");

        let mut set = HashSet::new();
        set.insert(email.clone());
        assert!(set.contains(&Email::parse("user@example.com").unwrap()));
    }

    #[quickcheck_macros::quickcheck]
    fn a_valid_email_is_parsed_successfully(valid_email: ValidEmailFixture) -> bool {
        Email::parse(valid_email.0.as_str()).is_ok()
    }
}

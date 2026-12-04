//! FORK: secrets for the calendar feature live in the macOS Keychain (login
//! keychain), never in files or logs.

const SERVICE: &str = "com.stigwart.notewright.calendar";

/// Keychain entry holding the Google client ID and secret (JSON).
pub const KEY_CLIENT: &str = "google-client";

/// Keychain entry holding one account's refresh token.
pub fn account_key(email: &str) -> String {
    format!("google-account:{}", email.to_ascii_lowercase())
}

/// FORK (decision P7-6): every calendar secret is kept in this one Keychain
/// entry, as a JSON object of key to value. macOS asks for the login password
/// once per entry after each app update, so one entry means one prompt.
const COMBINED_ACCOUNT: &str = "calendar-secrets";

type Secrets = std::collections::BTreeMap<String, String>;

fn parse_secrets(bytes: &[u8]) -> Result<Secrets, String> {
    serde_json::from_slice(bytes)
        .map_err(|_| "The calendar entry in the Keychain could not be read".to_string())
}

fn serialize_secrets(secrets: &Secrets) -> Result<Vec<u8>, String> {
    serde_json::to_vec(secrets).map_err(|e| format!("Could not prepare the Keychain entry: {}", e))
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{parse_secrets, serialize_secrets, Secrets, COMBINED_ACCOUNT, SERVICE};
    use security_framework::passwords;
    use std::collections::HashSet;
    use std::sync::Mutex;

    /// "The specified item could not be found in the keychain."
    const ERR_NOT_FOUND: i32 = -25300;

    /// The combined entry, read from the Keychain once per launch.
    struct Loaded {
        secrets: Secrets,
        /// Keys already looked for in the older one-entry-per-secret layout.
        legacy_checked: HashSet<String>,
    }

    static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

    fn with_loaded<T>(f: impl FnOnce(&mut Loaded) -> Result<T, String>) -> Result<T, String> {
        let mut guard = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            let secrets = match passwords::get_generic_password(SERVICE, COMBINED_ACCOUNT) {
                Ok(bytes) => parse_secrets(&bytes)?,
                Err(e) if e.code() == ERR_NOT_FOUND => Secrets::new(),
                Err(e) => return Err(format!("Could not read from the Keychain: {}", e)),
            };
            *guard = Some(Loaded {
                secrets,
                legacy_checked: HashSet::new(),
            });
        }
        f(guard.as_mut().expect("loaded above"))
    }

    fn save(secrets: &Secrets) -> Result<(), String> {
        if secrets.is_empty() {
            return match passwords::delete_generic_password(SERVICE, COMBINED_ACCOUNT) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == ERR_NOT_FOUND => Ok(()),
                Err(e) => Err(format!("Could not remove from the Keychain: {}", e)),
            };
        }
        passwords::set_generic_password(SERVICE, COMBINED_ACCOUNT, &serialize_secrets(secrets)?)
            .map_err(|e| format!("Could not save to the Keychain: {}", e))
    }

    pub fn set(key: &str, value: &str) -> Result<(), String> {
        with_loaded(|loaded| {
            let mut next = loaded.secrets.clone();
            next.insert(key.to_string(), value.to_string());
            save(&next)?;
            loaded.secrets = next;
            // The combined entry now holds the current value.
            loaded.legacy_checked.insert(key.to_string());
            let _ = passwords::delete_generic_password(SERVICE, key);
            Ok(())
        })
    }

    pub fn get(key: &str) -> Result<Option<String>, String> {
        with_loaded(|loaded| {
            if let Some(value) = loaded.secrets.get(key) {
                return Ok(Some(value.clone()));
            }
            if !loaded.legacy_checked.insert(key.to_string()) {
                return Ok(None);
            }
            let Some(value) = from_separate_entry(key) else {
                return Ok(None);
            };
            let mut next = loaded.secrets.clone();
            next.insert(key.to_string(), value.clone());
            match save(&next) {
                Ok(()) => {
                    loaded.secrets = next;
                    let _ = passwords::delete_generic_password(SERVICE, key);
                }
                Err(e) => log::warn!("Could not combine the calendar Keychain entries: {}", e),
            }
            Ok(Some(value))
        })
    }

    /// Earlier builds kept each secret in its own entry, first under the
    /// app's previous name (Meetnote). Either is moved into the combined
    /// entry the first time it is needed.
    fn from_separate_entry(key: &str) -> Option<String> {
        let old = crate::fork::previous_name::PREVIOUS_CALENDAR_SERVICE;
        let bytes = passwords::get_generic_password(SERVICE, key)
            .or_else(|_| passwords::get_generic_password(old, key))
            .ok()?;
        Some(String::from_utf8_lossy(&bytes).to_string())
    }

    pub fn delete(key: &str) -> Result<(), String> {
        with_loaded(|loaded| {
            if loaded.secrets.contains_key(key) {
                let mut next = loaded.secrets.clone();
                next.remove(key);
                save(&next)?;
                loaded.secrets = next;
            }
            loaded.legacy_checked.insert(key.to_string());
            match passwords::delete_generic_password(SERVICE, key) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == ERR_NOT_FOUND => Ok(()),
                Err(e) => Err(format!("Could not remove from the Keychain: {}", e)),
            }
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    const UNSUPPORTED: &str = "The calendar feature needs macOS";
    pub fn set(_key: &str, _value: &str) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }
    pub fn get(_key: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    pub fn delete(_key: &str) -> Result<(), String> {
        Ok(())
    }
}

pub use imp::{delete, get, set};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_keys_ignore_case() {
        assert_eq!(
            account_key("Me@Example.com"),
            "google-account:me@example.com"
        );
    }

    #[test]
    fn combined_entry_round_trips() {
        let mut secrets = Secrets::new();
        secrets.insert(KEY_CLIENT.to_string(), "{\"id\":\"x\"}".to_string());
        secrets.insert(account_key("a@example.com"), "token".to_string());
        let bytes = serialize_secrets(&secrets).unwrap();
        assert_eq!(parse_secrets(&bytes).unwrap(), secrets);
    }

    #[test]
    fn unreadable_combined_entry_is_an_error_without_its_content() {
        let err = parse_secrets(b"not json secret").unwrap_err();
        assert!(!err.contains("not json secret"));
    }
}

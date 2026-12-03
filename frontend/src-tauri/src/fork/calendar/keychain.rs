//! FORK: secrets for the calendar feature live in the macOS Keychain (login
//! keychain), never in files or logs.

const SERVICE: &str = "com.stigwart.meetnote.calendar";

/// Keychain entry holding the Google client ID and secret (JSON).
pub const KEY_CLIENT: &str = "google-client";

/// Keychain entry holding one account's refresh token.
pub fn account_key(email: &str) -> String {
    format!("google-account:{}", email.to_ascii_lowercase())
}

#[cfg(target_os = "macos")]
mod imp {
    use super::SERVICE;
    use security_framework::passwords;

    /// "The specified item could not be found in the keychain."
    const ERR_NOT_FOUND: i32 = -25300;

    pub fn set(key: &str, value: &str) -> Result<(), String> {
        passwords::set_generic_password(SERVICE, key, value.as_bytes())
            .map_err(|e| format!("Could not save to the Keychain: {}", e))
    }

    pub fn get(key: &str) -> Result<Option<String>, String> {
        match passwords::get_generic_password(SERVICE, key) {
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).to_string())),
            Err(e) if e.code() == ERR_NOT_FOUND => Ok(None),
            Err(e) => Err(format!("Could not read from the Keychain: {}", e)),
        }
    }

    pub fn delete(key: &str) -> Result<(), String> {
        match passwords::delete_generic_password(SERVICE, key) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERR_NOT_FOUND => Ok(()),
            Err(e) => Err(format!("Could not remove from the Keychain: {}", e)),
        }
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
}

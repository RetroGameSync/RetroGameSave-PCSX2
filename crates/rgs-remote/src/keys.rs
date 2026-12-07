// SPDX-License-Identifier: AGPL-3.0-or-later
//! The device's Ed25519 key. The private key is a file in the state folder and never leaves it;
//! only the public key is sent to the server during pairing.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ed25519_dalek::SigningKey;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const KEY_FILE: &str = "server-device.key";

pub fn key_path(state_dir: &Path) -> PathBuf {
    state_dir.join(KEY_FILE)
}

pub fn generate() -> io::Result<SigningKey> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| io::Error::other(format!("no secure random numbers available: {e}")))?;
    Ok(SigningKey::from_bytes(&seed))
}

pub fn public_key_b64(key: &SigningKey) -> String {
    STANDARD.encode(key.verifying_key().as_bytes())
}

/// Writes the key durably (temporary file, flush, rename). On Unix only the owner can read it; on
/// Windows the per-user local app data folder already restricts access.
pub fn save(state_dir: &Path, key: &SigningKey) -> io::Result<()> {
    let tmp = state_dir.join(format!("{KEY_FILE}.tmp"));
    let _ = fs::remove_file(&tmp);
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(STANDARD.encode(key.to_bytes()).as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, key_path(state_dir))
}

pub fn load(state_dir: &Path) -> io::Result<SigningKey> {
    let text = fs::read_to_string(key_path(state_dir))?;
    let bytes = STANDARD.decode(text.trim()).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "device key file is damaged"))?;
    let seed: [u8; 32] = bytes.try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "device key file is damaged"))?;
    Ok(SigningKey::from_bytes(&seed))
}

pub fn remove(state_dir: &Path) -> io::Result<()> {
    match fs::remove_file(key_path(state_dir)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("rgs-key-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let k = generate().unwrap();
        save(&dir, &k).unwrap();
        assert_eq!(load(&dir).unwrap().to_bytes(), k.to_bytes());
        assert_ne!(generate().unwrap().to_bytes(), k.to_bytes());
        fs::write(key_path(&dir), "garbage").unwrap();
        assert!(load(&dir).is_err());
        remove(&dir).unwrap();
        remove(&dir).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }
}

//! Key files (D-91).
//!
//! `consensus.key` holds the validator's Ed25519 seed and `noise.key` its
//! X25519 private and public keys, each as hex on one line, mode 0600. A key
//! file readable by group or others is refused, as is any of the
//! deterministic seeds the test kit uses (`[s; 32]`). Key material is never
//! logged or printed; only public keys are.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use sagittarius_crypto::Ed25519Signer;
use sagittarius_network::NoiseKeys;

use crate::api::{hex, unhex};

pub const CONSENSUS_KEY: &str = "consensus.key";
pub const NOISE_KEY: &str = "noise.key";

#[derive(Debug)]
pub enum KeyError {
    Io(io::Error),
    /// Group or others may read the file.
    Permissions {
        path: String,
        mode: u32,
    },
    Malformed(String),
    /// A deterministic test seed: never a real validator key.
    TestKey,
    Random(String),
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "key file: {e}"),
            Self::Permissions { path, mode } => write!(
                f,
                "{path} has mode {mode:o}; key files must not be readable by group or others (chmod 600)"
            ),
            Self::Malformed(path) => write!(f, "{path} is not a key file of the expected length"),
            Self::TestKey => write!(f, "refusing a deterministic test key"),
            Self::Random(e) => write!(f, "no randomness: {e}"),
        }
    }
}

impl std::error::Error for KeyError {}

impl From<io::Error> for KeyError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Writes `bytes` as hex to a new file with mode 0600; never overwrites.
fn write_secret(path: &Path, bytes: &[u8]) -> Result<(), KeyError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    writeln!(file, "{}", hex(bytes))?;
    file.sync_all()?;
    Ok(())
}

/// Reads a hex key file of `len` bytes, refusing loose permissions.
fn read_secret(path: &Path, len: usize) -> Result<Vec<u8>, KeyError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path)?.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(KeyError::Permissions {
                path: path.display().to_string(),
                mode,
            });
        }
    }
    let text = fs::read_to_string(path)?;
    unhex(text.trim())
        .filter(|b| b.len() == len)
        .ok_or_else(|| KeyError::Malformed(path.display().to_string()))
}

/// Whether `seed` is one of the test kit's deterministic seeds.
pub fn is_test_seed(seed: &[u8; 32]) -> bool {
    seed.iter().all(|b| *b == seed[0])
}

/// The public parts of a generated key pair, for the genesis and peers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKeys {
    pub consensus: [u8; 32],
    pub noise: [u8; 32],
}

/// Generates both keys into `dir` (created if absent; existing key files
/// are never overwritten).
///
/// # Errors
///
/// If a key file exists, the directory cannot be written, or the operating
/// system has no randomness.
pub fn generate(dir: &Path) -> Result<PublicKeys, KeyError> {
    fs::create_dir_all(dir)?;
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| KeyError::Random(e.to_string()))?;
    if is_test_seed(&seed) {
        return Err(KeyError::Random("degenerate seed".into()));
    }
    let noise = NoiseKeys::generate().map_err(|e| KeyError::Random(e.to_string()))?;
    let consensus = *Ed25519Signer::from_seed(seed).public_key().as_bytes();
    write_secret(&dir.join(CONSENSUS_KEY), &seed)?;
    let mut both = noise.private.to_vec();
    both.extend_from_slice(&noise.public);
    write_secret(&dir.join(NOISE_KEY), &both)?;
    Ok(PublicKeys {
        consensus,
        noise: noise.public,
    })
}

/// Loads the consensus signing key.
///
/// # Errors
///
/// As [`KeyError`].
pub fn consensus(path: &Path) -> Result<Ed25519Signer, KeyError> {
    let bytes = read_secret(path, 32)?;
    let seed: [u8; 32] = bytes
        .try_into()
        .map_err(|_| KeyError::Malformed(path.display().to_string()))?;
    if is_test_seed(&seed) {
        return Err(KeyError::TestKey);
    }
    Ok(Ed25519Signer::from_seed(seed))
}

/// Loads the Noise static key pair.
///
/// # Errors
///
/// As [`KeyError`].
pub fn noise(path: &Path) -> Result<NoiseKeys, KeyError> {
    let bytes = read_secret(path, 64)?;
    let private: [u8; 32] = bytes[..32]
        .try_into()
        .map_err(|_| KeyError::Malformed(path.display().to_string()))?;
    let public: [u8; 32] = bytes[32..]
        .try_into()
        .map_err(|_| KeyError::Malformed(path.display().to_string()))?;
    Ok(NoiseKeys { private, public })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("sagittarius-keys-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn generated_keys_load_and_are_never_overwritten() {
        let d = dir("gen");
        let public = generate(&d).unwrap();
        let signer = consensus(&d.join(CONSENSUS_KEY)).unwrap();
        assert_eq!(*signer.public_key().as_bytes(), public.consensus);
        assert_eq!(noise(&d.join(NOISE_KEY)).unwrap().public, public.noise);
        assert!(matches!(generate(&d), Err(KeyError::Io(_))), "no overwrite");
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn loose_permissions_test_seeds_and_junk_are_refused() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("bad");
        generate(&d).unwrap();
        let key = d.join(CONSENSUS_KEY);
        fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(consensus(&key), Err(KeyError::Permissions { .. })));
        let test = d.join("test.key");
        write_secret(&test, &[7; 32]).unwrap();
        assert!(matches!(consensus(&test), Err(KeyError::TestKey)));
        let short = d.join("short.key");
        write_secret(&short, &[1, 2, 3]).unwrap();
        assert!(matches!(consensus(&short), Err(KeyError::Malformed(_))));
        let _ = fs::remove_dir_all(&d);
    }
}

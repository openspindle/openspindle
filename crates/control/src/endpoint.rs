//! The token file: where the channel listens and the token a client says hello with. Only the
//! user can read it; it lives as long as the channel.

use std::fs::OpenOptions;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The token file's name, in the app's data folder.
pub const ENDPOINT_FILE: &str = "control.json";

/// How long a stale-file check waits for the old port to answer.
const PROBE: Duration = Duration::from_millis(300);

/// What the token file holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    /// Always 127.0.0.1.
    pub host: String,
    pub port: u16,
    /// 64 hex digits: 256 random bits.
    pub token: String,
    /// The app's process, for people reading the file.
    pub pid: u32,
}

impl Endpoint {
    pub fn address(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port))
    }

    /// Reads the token file at `path`.
    pub fn read(path: &Path) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        serde_json::from_str(&text)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }

    /// Writes it to `path`, which must not exist. On Unix the file is created readable by the
    /// user alone before anything is written to it.
    pub(crate) fn write_new(&self, path: &Path) -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        let text = serde_json::to_vec_pretty(self)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        file.write_all(&text)?;
        file.sync_all()
    }
}

/// Clears the way for a new token file at `path`: removes one whose channel no longer answers,
/// and refuses when another app's channel still does.
pub(crate) fn clear_stale(path: &Path) -> std::io::Result<()> {
    let Ok(old) = Endpoint::read(path) else {
        return match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    };
    if TcpStream::connect_timeout(&old.address(), PROBE).is_ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            format!("another OpenSpindle serves its control channel on port {} (pid {})", old.port, old.pid),
        ));
    }
    log::info!("Removing the stale control file of pid {}", old.pid);
    std::fs::remove_file(path)
}

/// The token file in the data folder `folder`.
pub(crate) fn path_in(folder: &Path) -> PathBuf {
    folder.join(ENDPOINT_FILE)
}

/// A fresh token: 256 bits from the system's random source, as hex.
pub(crate) fn token() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Whether two tokens are the same, taking as long whatever their first difference.
pub(crate) fn same_token(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

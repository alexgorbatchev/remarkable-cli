use crate::{
    error::{Error, Result, ResultExt, read_file},
    library::Library,
};
use remarkable_cloud::{Client, ClientOptions, Endpoints, ErrorKind};
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub config: String,
    pub cache_dir: String,
    pub debug: bool,
    pub no_cache: bool,
}
pub fn config_path(override_path: &str) -> PathBuf {
    if !override_path.is_empty() {
        return override_path.into();
    }
    if let Some(value) = std::env::var_os("REMARKABLE_CONFIG").filter(|s| !s.is_empty()) {
        return value.into();
    }
    let home = dirs::home_dir();
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".config")));
    if let Some(path) = xdg
        .map(|p| p.join("remarkable-cli/credentials"))
        .filter(|p| p.exists())
    {
        return path;
    }
    home.map_or_else(|| PathBuf::from(".rmapi"), |home| home.join(".rmapi"))
}
pub fn cache_dir(override_path: &str) -> PathBuf {
    if !override_path.is_empty() {
        return override_path.into();
    }
    if let Some(value) = std::env::var_os("REMARKABLE_CACHE_DIR").filter(|s| !s.is_empty()) {
        return value.into();
    }
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".cache")))
        .unwrap_or_else(|| ".cache".into())
        .join("remarkable-cli")
}
impl Options {
    /// The library of the configured account. It caches downloads itself, so the
    /// client reads every blob from the cloud.
    pub fn library(&self) -> Result<Library> {
        let path = config_path(&self.config);
        if matches!(std::fs::metadata(&path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        {
            return Err(Error::Credentials(path.display().to_string()));
        }
        validate_credentials(&read_file(&path).context("initializing cloud client")?)
            .context("load configured credentials")
            .context("initializing cloud client")?;
        let client = client(Some(path)).context("initializing cloud client")?;
        let cache = (!self.no_cache).then(|| cache_dir(&self.cache_dir));
        Ok(Library::new(client, cache))
    }
}

/// Credentials are rmapi `key: value` lines. Anything else, such as JSON, is
/// rejected instead of being read as a file without tokens.
fn validate_credentials(data: &[u8]) -> Result<()> {
    for (index, line) in String::from_utf8_lossy(data).lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line
            .split_once(':')
            .is_none_or(|(key, _)| key.contains(['{', '}', '[', ']', '"']))
        {
            return Err(remarkable_cloud::Error::Domain {
                kind: ErrorKind::InvalidConfig,
                message: format!(
                    "line {}: expected rmapi key: value text, not JSON",
                    index + 1
                ),
            }
            .into());
        }
    }
    Ok(())
}

/// A client using the credentials at `config_path`, or none to pair a device.
pub fn client(config_path: Option<PathBuf>) -> Result<Client> {
    let mut options = ClientOptions {
        config_path,
        ..ClientOptions::default()
    };
    if let Ok(host) = std::env::var("REMARKABLE_HOST")
        && !host.is_empty()
    {
        options.endpoints = Endpoints {
            raw_host: host.clone(),
            webapp_host: host.clone(),
            storage_host: host.clone(),
        };
        options.auth_base_url = host;
    }
    Ok(Client::new(options)?)
}

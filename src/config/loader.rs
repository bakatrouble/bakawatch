//! Layered loading with `rune-config`.
//!
//! Layers, lowest first: the TOML file (only when selected), the `.env` file
//! (only when selected), the environment, and the flags. The serde defaults
//! in each owning crate's `Default` impl fill whatever no layer sets, so
//! there is no separate defaults layer.
//!
//! The environment reader uses an empty prefix: every name is matched, the
//! rest is lower-cased and split on `__`, so `STORE__VALKEY_URL` becomes
//! `store.valkey_url` and `PORT` stays `port`. Because that would also take
//! in unrelated process variables, [`config_env_vars`] keeps only `PORT` and
//! the names under a known section first.
//!
//! Two kinds of setting need an explicit mapping (the reader's automatic
//! kind guessing cannot produce them from text): booleans, so `1`/`yes`/`on`
//! keep working the way clap's parser accepted them, and the one list,
//! so `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS=a,b` is a list and not a string.

use std::path::{Path, PathBuf};

use rune_config::{
    CliOverrides, ConfigErrors, ConfigLoader, DotenvOptions, EnvMapping, LoadedConfig, ValueKind,
};

use crate::config::ServeArgs;
use crate::config::ServeFlags;

/// The sections a setting can live under; see `docs/configuration.md`.
const SECTIONS: [&str; 6] = ["store", "media", "realtime", "auth", "telemetry", "api"];

/// Keys whose values may carry `user:pass@` credentials, so the source
/// report hides them. (`auth.oidc_client_secret` needs no entry: the loader
/// already hides secret-looking names.) `media.jellyfin` holds API keys
/// inside a list, so the whole list is hidden.
const SECRET_KEYS: [&str; 6] = [
    "store.valkey_url",
    "store.database_url",
    "media.http_proxy",
    "media.https_proxy",
    "media.no_proxy",
    "media.jellyfin",
];

/// The two optional file layers. `None` means "not selected", and then no
/// file is read at all.
#[derive(Debug, Clone, Default)]
pub struct FileLayers {
    /// TOML file from `--config` or `BAKAWATCH_CONFIG`.
    pub config: Option<PathBuf>,
    /// `.env` file from `--env-file` or `BAKAWATCH_ENV_FILE`.
    pub env_file: Option<PathBuf>,
}

impl FileLayers {
    /// The files these flags and this environment select (`--flag` first).
    #[must_use]
    fn selected_by(flags: &ServeFlags) -> Self {
        Self {
            config: flags
                .config
                .clone()
                .or_else(|| env_path("BAKAWATCH_CONFIG")),
            env_file: flags
                .env_file
                .clone()
                .or_else(|| env_path("BAKAWATCH_ENV_FILE")),
        }
    }
}

/// The typed settings plus the per-key source report, secrets redacted.
#[derive(Debug, Clone)]
pub struct Loaded {
    /// The merged settings.
    pub config: ServeArgs,
    /// One `key = value  # layer` line per setting, safe to log.
    pub report: String,
}

/// Name of the TOML file read from the working directory when no file is
/// selected.
pub const DEFAULT_CONFIG_FILE: &str = "config.toml";

/// The default config file of `dir`, only when it exists as a file.
#[must_use]
pub fn default_config_file(dir: &Path) -> Option<PathBuf> {
    let path = dir.join(DEFAULT_CONFIG_FILE);
    path.is_file().then_some(path)
}

/// Loads the serve settings for this process: the file layers (the named ones,
/// else `./config.toml` when it exists), the environment, then the flags.
///
/// # Errors
///
/// Every problem in every layer, each naming its layer and, where known, its
/// key.
pub fn load(flags: &ServeFlags) -> Result<Loaded, ConfigErrors> {
    let mut files = FileLayers::selected_by(flags);
    // Nothing named on purpose: `./config.toml` is used when it exists, so a
    // checkout or a directory can carry its settings without a flag. Absent
    // means no file layer at all.
    if files.config.is_none() {
        files.config = default_config_file(Path::new("."));
    }
    load_with(flags, &files, config_env_vars())
}

/// Loads the serve settings from explicit inputs instead of the process.
///
/// # Errors
///
/// Every problem in every layer, each naming its layer and, where known, its
/// key.
pub fn load_with(
    flags: &ServeFlags,
    files: &FileLayers,
    vars: impl IntoIterator<Item = (String, String)>,
) -> Result<Loaded, ConfigErrors> {
    let mapping = env_mapping();
    let mut builder = ConfigLoader::new();
    if let Some(path) = &files.config {
        // Required: a `--config` file the caller named must exist.
        builder = builder.with_project_file(path, true);
    }
    if let Some(path) = &files.env_file {
        // Required, and never expanded: values are taken literally.
        builder = builder.with_dotenv_file(path, true, &mapping, &DotenvOptions::new());
    }
    let loaded = builder
        .with_env(vars, &mapping)
        .with_cli(&flags.overrides())
        .load()?;
    finish(&loaded)
}

/// The settings a bare set of overrides produces: defaults plus the
/// overrides, with no file and no environment layer.
///
/// # Errors
///
/// A malformed override key or a value of the wrong type.
pub fn settings_from_overrides(cli: &CliOverrides) -> Result<ServeArgs, ConfigErrors> {
    let loaded = ConfigLoader::new().with_cli(cli).load()?;
    finish(&loaded).map(|loaded| loaded.config)
}

/// Deserializes the merged table and builds the redacted report.
fn finish(loaded: &LoadedConfig) -> Result<Loaded, ConfigErrors> {
    let config = loaded.deserialize::<ServeArgs>()?;
    Ok(Loaded {
        config,
        report: redacted_report(loaded),
    })
}

/// The per-key source report with credential-bearing keys hidden.
#[must_use]
pub fn redacted_report(loaded: &LoadedConfig) -> String {
    loaded
        .report_with(|key| SECRET_KEYS.contains(&key))
        .to_string()
}

/// The mapping from environment names (and `.env` names) to config keys.
#[must_use]
pub fn env_mapping() -> EnvMapping {
    EnvMapping::new()
        .prefix("")
        .var_as(
            "MEDIA__PROXY_ALLOW_PRIVATE_HOSTS",
            "media.proxy_allow_private_hosts",
            ValueKind::StringList,
        )
        // Explicit kinds: an API key may look like a number, and the
        // automatic guess would turn it into an integer.
        .var_as(
            "MEDIA__JELLYFIN_BASE_URL",
            "media.jellyfin_base_url",
            ValueKind::String,
        )
        .var_as(
            "MEDIA__JELLYFIN_API_KEY",
            "media.jellyfin_api_key",
            ValueKind::String,
        )
        .var_as(
            "AUTH__LOCAL_AUTH_ENABLED",
            "auth.local_auth_enabled",
            ValueKind::Boolean,
        )
        .var_as(
            "AUTH__ALLOW_ANONYMOUS",
            "auth.allow_anonymous",
            ValueKind::Boolean,
        )
        .var_as(
            "REALTIME__YOUTUBE_CAPTION_ENRICH",
            "realtime.youtube_caption_enrich",
            ValueKind::Boolean,
        )
        .var_as(
            "REALTIME__YOUTUBE_IFRAME_DEFAULT",
            "realtime.youtube_iframe_default",
            ValueKind::Boolean,
        )
}

/// `PORT` and every `<SECTION>__<KEY>` variable of this process, as UTF-8
/// pairs. Unrelated variables (`PATH`, `HOME`, a stale `VALKEY_URL`) never
/// reach the loader.
#[must_use]
fn config_env_vars() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .filter(|(name, _)| is_config_var(name))
        .collect()
}

/// Whether `name` is one of this server's settings.
fn is_config_var(name: &str) -> bool {
    if name.eq_ignore_ascii_case("PORT") {
        return true;
    }
    name.split_once("__").is_some_and(|(section, key)| {
        !key.is_empty() && SECTIONS.iter().any(|s| section.eq_ignore_ascii_case(s))
    })
}

/// A non-empty path from `name` in this process's environment.
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

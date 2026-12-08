//! Finding, reading and walking the file.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::de::{self, DeserializeOwned, DeserializeSeed, IgnoredAny, MapAccess, Visitor};

use super::args::Args;
use super::infra::{self, InfraConfig};

/// Read from the working directory when no path is given.
pub const DEFAULT_PATH: &str = "config.yaml";

/// A section's settings type, owned by the crate the section configures.
pub trait Section: DeserializeOwned {
    /// Its top-level key.
    const NAME: &'static str;
}

/// What is wrong with the config file; the message names the file.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ConfigError(String);

/// The config file, read once at startup.
#[derive(Debug, Clone)]
pub struct ConfigFile {
    path: PathBuf,
    text: String,
    check: bool,
    read: Arc<Mutex<BTreeSet<&'static str>>>,
}

impl ConfigFile {
    /// From the command line of the binary `name` at `version`, `[--check-config] [CONFIG]`.
    ///
    /// # Errors
    /// [`ConfigError`] when the file cannot be read.
    pub fn from_args(name: &'static str, version: &'static str) -> Result<Self, ConfigError> {
        let args = Args::of_process(name, version);
        let mut file = Self::read(args.config)?;
        file.check = args.check_config;
        Ok(file)
    }

    /// The file at `path`, read whole.
    ///
    /// # Errors
    /// [`ConfigError`] when the file cannot be read.
    pub fn read(path: impl Into<PathBuf>) -> Result<Self, ConfigError> {
        let path = path.into();
        let text = std::fs::read_to_string(&path).map_err(|err| {
            ConfigError(format!("cannot read config file {}: {err}", path.display()))
        })?;
        Ok(Self::from_text(path, text))
    }

    /// A file already in memory; `path` only names it in errors.
    pub fn from_text(path: impl Into<PathBuf>, text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            text: text.into(),
            check: false,
            read: Arc::default(),
        }
    }

    /// Whether the binary was started with `--check-config`.
    pub fn checking(&self) -> bool {
        self.check
    }

    /// The top-level keys read so far, in name order.
    pub fn read_keys(&self) -> Vec<&'static str> {
        self.read
            .lock()
            .expect("config record")
            .iter()
            .copied()
            .collect()
    }

    /// The top-level keys the file holds, in file order.
    ///
    /// # Errors
    /// [`ConfigError`] when the file does not read as a YAML map.
    pub fn top_level_keys(&self) -> Result<Vec<String>, ConfigError> {
        self.walk(Keys::default())
    }

    /// Called once a binary has loaded its config (`lifecycle::started`): with `--check-config`,
    /// print what was read and exit.
    ///
    /// # Errors
    /// [`ConfigError`] with `--check-config` when the file's top-level keys cannot be read
    /// (`top_level_keys`).
    #[expect(
        clippy::print_stdout,
        reason = "--check-config's report is what the binary prints"
    )]
    pub(crate) fn checked(&self) -> Result<(), ConfigError> {
        if !self.check {
            return Ok(());
        }
        let present = self.top_level_keys()?;
        println!("{}: valid for this binary", self.path.display());
        println!("read: {}", self.read_keys().join(" "));
        println!("present: {}", present.join(" "));
        std::process::exit(0);
    }

    fn mark(&self, keys: &[&'static str]) {
        self.read.lock().expect("config record").extend(keys);
    }

    /// The file's path, as it was given.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The top-level infrastructure keys, defaults for those absent.
    ///
    /// # Errors
    /// [`ConfigError`] when the file does not read as a YAML map, or an infrastructure key holds a
    /// value of the wrong type.
    pub fn infra(&self) -> Result<InfraConfig, ConfigError> {
        self.mark(infra::KEYS);
        self.walk(Infra::default())
    }

    /// A section whose every key has a default: absent (or empty) means all defaults.
    ///
    /// # Errors
    /// [`ConfigError`] when the file does not read as a YAML map, or the section holds a key or a
    /// value its type refuses.
    pub fn section<T: Section + Default>(&self) -> Result<T, ConfigError> {
        Ok(self.optional_section()?.unwrap_or_default())
    }

    /// A section whose presence is itself a setting (an adaptor that is only used when configured).
    ///
    /// # Errors
    /// [`ConfigError`] when the file does not read as a YAML map, or the section holds a key or a
    /// value its type refuses.
    pub fn optional_section<T: Section>(&self) -> Result<Option<T>, ConfigError> {
        self.mark(&[T::NAME]);
        self.walk(Pick::<T>(None))
    }

    /// A section that holds values without a default.
    ///
    /// # Errors
    /// [`ConfigError`] when the file does not read as a YAML map, the section is absent (or empty),
    /// or it holds a key or a value its type refuses.
    pub fn required_section<T: Section>(&self) -> Result<T, ConfigError> {
        self.optional_section()?
            .ok_or_else(|| self.invalid(format!("section `{}` is required", T::NAME)))
    }

    /// `value`, or an error saying that `key` is required.
    ///
    /// # Errors
    /// [`ConfigError`] saying that `key` is required, when `value` is `None`.
    pub fn required<T>(&self, value: Option<T>, key: &str) -> Result<T, ConfigError> {
        value.ok_or_else(|| self.invalid(format!("`{key}` is required")))
    }

    /// An error about this file.
    pub fn invalid(&self, message: impl fmt::Display) -> ConfigError {
        ConfigError(format!("{}: {message}", self.path.display()))
    }

    fn walk<C: Collect>(&self, collect: C) -> Result<C::Output, ConfigError> {
        serde_saphyr::with_deserializer_from_str(&self.text, |de| Walk(collect).deserialize(de))
            .map_err(|err| self.invalid(err))
    }
}

/// Takes what it wants out of the top-level map.
trait Collect: Sized {
    type Output;

    /// Deserialize the value of `key` if wanted; false leaves it skipped.
    fn take<'de, A: MapAccess<'de>>(&mut self, key: &str, map: &mut A) -> Result<bool, A::Error>;

    fn finish(self) -> Self::Output;
}

/// The top level: a map, or an empty document.
struct Walk<C>(C);

impl<'de, C: Collect> DeserializeSeed<'de> for Walk<C> {
    type Value = C::Output;

    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<C::Output, D::Error> {
        d.deserialize_option(self)
    }
}

impl<'de, C: Collect> Visitor<'de> for Walk<C> {
    type Value = C::Output;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a map of configuration keys")
    }

    fn visit_none<E: de::Error>(self) -> Result<C::Output, E> {
        Ok(self.0.finish())
    }

    fn visit_unit<E: de::Error>(self) -> Result<C::Output, E> {
        Ok(self.0.finish())
    }

    fn visit_some<D: de::Deserializer<'de>>(self, d: D) -> Result<C::Output, D::Error> {
        d.deserialize_map(self)
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<C::Output, A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if !self.0.take(&key, &mut map)? {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(self.0.finish())
    }
}

#[derive(Default)]
struct Infra(InfraConfig);

impl Collect for Infra {
    type Output = InfraConfig;

    fn take<'de, A: MapAccess<'de>>(&mut self, key: &str, map: &mut A) -> Result<bool, A::Error> {
        let cfg = &mut self.0;
        match key {
            "valkey_url" => cfg.valkey_url = map.next_value()?,
            "postgres_url" => cfg.postgres_url = map.next_value()?,
            "planner_url" => cfg.planner_url = map.next_value()?,
            "worker_url" => cfg.worker_url = map.next_value()?,
            "log_format" => cfg.log_format = map.next_value()?,
            _ => {
                debug_assert!(!infra::KEYS.contains(&key), "infra key {key} not taken");
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn finish(self) -> InfraConfig {
        self.0
    }
}

struct Pick<T>(Option<T>);

impl<T: Section> Collect for Pick<T> {
    type Output = Option<T>;

    fn take<'de, A: MapAccess<'de>>(&mut self, key: &str, map: &mut A) -> Result<bool, A::Error> {
        if key != T::NAME {
            return Ok(false);
        }
        self.0 = map.next_value::<Option<T>>()?;
        Ok(true)
    }

    fn finish(self) -> Option<T> {
        self.0
    }
}

/// Every top-level key, in file order.
#[derive(Default)]
struct Keys(Vec<String>);

impl Collect for Keys {
    type Output = Vec<String>;

    fn take<'de, A: MapAccess<'de>>(&mut self, key: &str, _: &mut A) -> Result<bool, A::Error> {
        self.0.push(key.to_string());
        Ok(false)
    }

    fn finish(self) -> Vec<String> {
        self.0
    }
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::config::{Config, ConfigSource};
use crate::file_discovery::{
    ExcludeFilter, FileDiscoveryError, FileKind, collect_lint_files_filtered,
};

#[derive(Clone)]
pub(crate) struct CliConfig {
    pub explicit: Option<PathBuf>,
    pub no_config: bool,
}

pub(crate) type ConfiguredFile<T> = (PathBuf, FileKind, Arc<T>);

pub(crate) enum DiscoveryError {
    Config(String),
    Walk(FileDiscoveryError),
}

impl CliConfig {
    /// Resolve a direct input. A pathless input uses the working directory.
    pub(crate) fn load(&self, path: Option<&Path>) -> Result<Config, String> {
        let cwd = current_dir()?;
        let directory = path.map_or(cwd.as_path(), |path| file_directory(path, &cwd));
        Config::resolve(self.explicit.as_deref(), self.no_config, directory)
            .map(|(config, _)| config)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn load_stdin(
        &self,
        path: Option<&Path>,
        exclude: &[String],
    ) -> Result<Config, String> {
        let cwd = current_dir()?;
        let path = path.map(|path| cwd.join(path));
        let directory = if !self.no_config
            && self.explicit.is_none()
            && let Some(path) = path.as_deref()
        {
            stdin_directory(file_directory(path, &cwd))?
        } else {
            &cwd
        };
        let (config, source) = Config::resolve(self.explicit.as_deref(), self.no_config, directory)
            .map_err(|error| error.to_string())?;
        // Validate exclude patterns just as for named input.
        exclude_filter(&config, &source, &cwd, exclude)?;
        Ok(config)
    }

    /// Resolve and validate all configs before any file is modified.
    pub(crate) fn discover<T: Send + Sync + 'static>(
        &self,
        paths: &[PathBuf],
        exclude: Vec<String>,
        force_exclude: bool,
        prepare: impl Fn(Config) -> T + Send + 'static,
    ) -> Result<Vec<ConfiguredFile<T>>, DiscoveryError> {
        let cwd = current_dir().map_err(DiscoveryError::Config)?;
        let discovery = Arc::new(Mutex::new(ConfigDiscovery {
            cli: self.clone(),
            cwd,
            exclude,
            force_exclude,
            prepare,
            directories: HashMap::new(),
            settings: HashMap::new(),
            error: None,
        }));
        let filters = Arc::clone(&discovery);
        let files = collect_lint_files_filtered(paths, move |path, is_dir, explicit| {
            let mut filters = filters.lock().unwrap();
            if filters.error.is_some() {
                return false;
            }
            match filters.includes(path, is_dir, explicit) {
                Ok(include) => include,
                Err(error) => {
                    filters.error = Some(error);
                    false
                }
            }
        });
        let mut discovery = discovery.lock().unwrap();
        if let Some(error) = discovery.error.take() {
            return Err(DiscoveryError::Config(error));
        }
        files
            .map_err(DiscoveryError::Walk)?
            .into_iter()
            .map(|(path, kind)| {
                let absolute = absolute_path(&discovery.cwd, &path);
                let directory = absolute.parent().unwrap_or(&absolute);
                let settings = discovery
                    .for_directory(directory)
                    .map_err(DiscoveryError::Config)?;
                Ok((path, kind, Arc::clone(&settings.options)))
            })
            .collect()
    }
}

struct DirectorySettings<T> {
    exclude: ExcludeFilter,
    options: Arc<T>,
}

struct ConfigDiscovery<T, F> {
    cli: CliConfig,
    cwd: PathBuf,
    exclude: Vec<String>,
    force_exclude: bool,
    prepare: F,
    directories: HashMap<PathBuf, ConfigSource>,
    settings: HashMap<ConfigSource, DirectorySettings<T>>,
    error: Option<String>,
}

impl<T, F: Fn(Config) -> T> ConfigDiscovery<T, F> {
    fn includes(&mut self, path: &Path, is_dir: bool, explicit: bool) -> Result<bool, String> {
        let absolute = absolute_path(&self.cwd, path);
        if is_dir && explicit {
            self.for_directory(&absolute)?;
            return Ok(true);
        }

        // The parent config decides whether we can enter a child directory.
        let directory = absolute.parent().unwrap_or(&absolute);
        let settings = self.for_directory(directory)?;
        Ok(if explicit {
            !settings.exclude.force_excludes(&absolute)
        } else {
            !settings.exclude.is_excluded(&absolute, is_dir)
        })
    }

    fn for_directory(&mut self, directory: &Path) -> Result<&DirectorySettings<T>, String> {
        let directory = if self.cli.no_config || self.cli.explicit.is_some() {
            self.cwd.clone()
        } else {
            self.cwd.join(directory)
        };
        let source = match self.directories.entry(directory) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let source = ConfigSource::for_directory(
                    self.cli.explicit.as_deref(),
                    self.cli.no_config,
                    entry.key(),
                )
                .map_err(|error| error.to_string())?;
                entry.insert(source)
            }
        };

        // Several directories can share one config. Parse it and compile its
        // exclusions only once, including when it comes from a user fallback.
        let settings = match self.settings.entry(source.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let config = match source.path() {
                    Some(path) => Config::load_from(path).map_err(|error| error.to_string())?,
                    None => Config::default(),
                };
                let exclude = exclude_filter(&config, source, &self.cwd, &self.exclude)?
                    .with_force_exclude(self.force_exclude);
                entry.insert(DirectorySettings {
                    exclude,
                    options: Arc::new((self.prepare)(config)),
                })
            }
        };
        Ok(settings)
    }
}

fn exclude_filter(
    config: &Config,
    source: &ConfigSource,
    cwd: &Path,
    exclude: &[String],
) -> Result<ExcludeFilter, String> {
    let root = absolute_path(cwd, source.exclude_root(cwd));
    ExcludeFilter::new(&root, &config.exclude_patterns(exclude)).map_err(|error| error.to_string())
}

fn current_dir() -> Result<PathBuf, String> {
    std::env::current_dir()
        .map_err(|error| format!("cannot determine the current directory: {error}"))
}

fn file_directory<'a>(path: &'a Path, cwd: &'a Path) -> &'a Path {
    path.parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or(cwd)
}

// A buffer can name a file in a directory that has not been created yet.
fn stdin_directory(directory: &Path) -> Result<&Path, String> {
    for ancestor in directory.ancestors() {
        match std::fs::metadata(ancestor) {
            Ok(metadata) if metadata.is_dir() => return Ok(ancestor),
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) => {}
            Err(error) => return Err(format!("cannot access {}: {error}", ancestor.display())),
        }
    }
    Err(format!("no existing directory for {}", directory.display()))
}

fn absolute_path(cwd: &Path, path: &Path) -> PathBuf {
    let path: PathBuf = cwd.join(path).components().collect();
    // Gitignore matching strips the root from the written path. Resolve parent
    // components through the filesystem so they work across symlinks as well.
    // Keep the final spelling for named files (including symlinks).
    if path
        .components()
        .any(|component| component == std::path::Component::ParentDir)
    {
        if let Some((parent, name)) = path.parent().zip(path.file_name()) {
            return parent
                .canonicalize()
                .map(|directory| directory.join(name))
                .unwrap_or(path);
        }
        return path.canonicalize().unwrap_or(path);
    }
    path
}

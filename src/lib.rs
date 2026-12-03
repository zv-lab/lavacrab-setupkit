//! LavaCrab SetupKit: a WordPress-style setup wizard for Laravel for Rust applications.
//!
//! Register [`SetupKit`] as a service provider. Until the application is installed, every page
//! leads to `/install`, where the visitor picks a language, enters the setup token the server
//! logged at startup, and walks through the steps: the built-in requirements, database and
//! migration steps, then the application's own [`Step`]s, such as creating the first account.
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(
//!         SetupKit::new("Acme")
//!             .database([Driver::Postgres])
//!             .step(CreateAccount)
//!             .translations("id", include_str!("../lang/id.json")),
//!     );
//! })
//! ```
//!
//! The installer stays out of the way in tests: it only runs in the `testing` environment when
//! `SETUPKIT_ENABLED=true`. Set `SETUPKIT_ENABLED=false` to turn it off anywhere.

mod console;
mod env_file;
mod extend;
mod gate;
mod http;
mod i18n;
mod step;
mod steps;
mod theme;

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use laravel::config::app::Environment;
use laravel::config::database::ConnectionConfig;
use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::crypt::Encrypter;
use laravel::foundation::ServiceProvider;

pub use async_trait::async_trait;
pub use env_file::EnvFile;
pub use extend::{Extension, Handoff, Labels, RequireHttps, Requirement};
pub use step::{Check, CheckState, Choice, Context, Field, FieldKind, Input, Rejection, Step, Width};
pub use steps::database::Driver;
pub use theme::{Rail, Scheme, Theme, Toasts};

/// A line or link the application adds to the foot of every page.
#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct FooterItem {
    pub(crate) text: String,
    pub(crate) url: Option<String>,
}

use crate::extend::Placement;
use crate::i18n::Translations;

/// Runs the application's migrations against a database, given the variables that select it.
pub type MigrationRunner =
    Arc<dyn Fn(Vec<(String, String)>) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync>;

/// The setup wizard, and the service provider that installs it.
#[derive(Clone)]
pub struct SetupKit {
    inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) name: String,
    pub(crate) theme: Theme,
    pub(crate) logo: Option<&'static str>,
    pub(crate) home: String,
    pub(crate) version: Option<String>,
    pub(crate) footer: Vec<FooterItem>,
    pub(crate) drivers: Vec<Driver>,
    pub(crate) app_steps: Vec<Arc<dyn Step>>,
    placed: Vec<(Placement, Arc<dyn Step>)>,
    labels: HashMap<&'static str, Labels>,
    pub(crate) requirements: Vec<Arc<dyn Requirement>>,
    pub(crate) handoff: Option<Arc<dyn Handoff>>,
    pub(crate) translations: Translations,
    pub(crate) locales: Vec<(String, String)>,
    /// Flag images by locale code, as URLs.
    pub(crate) flags: HashMap<String, String>,
    pub(crate) runner: Option<MigrationRunner>,
    env_file_override: Option<PathBuf>,
    storage_override: Option<PathBuf>,
    runtime: OnceLock<Runtime>,
    installed: AtomicBool,
    pub(crate) connection: Mutex<Option<(String, ConnectionConfig)>>,
}

/// What the installer learns from the application's configuration at startup.
pub(crate) struct Runtime {
    pub(crate) enabled: bool,
    pub(crate) env_file: EnvFile,
    pub(crate) storage: PathBuf,
    pub(crate) base_path: PathBuf,
    pub(crate) url: String,
    /// Whether the server's environment, rather than `.env`, sets the database.
    pub(crate) database_from_environment: bool,
    pub(crate) generated_key: bool,
    /// Whether `.env` was copied from `.env.example` after the configuration was read.
    pub(crate) created_env_file: bool,
}

impl SetupKit {
    /// An installer for the application called `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: Arc::new(Inner {
                name: name.into(),
                theme: Theme::new(),
                logo: None,
                home: "/".to_owned(),
                version: None,
                footer: Vec::new(),
                drivers: Vec::new(),
                app_steps: Vec::new(),
                placed: Vec::new(),
                labels: HashMap::new(),
                requirements: Vec::new(),
                handoff: None,
                translations: Translations::bundled(),
                locales: vec![
                    ("en".into(), "English".into()),
                    ("id".into(), "Bahasa Indonesia".into()),
                ],
                flags: [("en", "gb"), ("id", "id")]
                    .into_iter()
                    .map(|(code, country)| (code.to_owned(), format!("/vendor/setupkit/flags/{country}.svg")))
                    .collect(),
                runner: None,
                env_file_override: None,
                storage_override: None,
                runtime: OnceLock::new(),
                installed: AtomicBool::new(false),
                connection: Mutex::new(None),
            }),
        }
    }

    fn configure(mut self, change: impl FnOnce(&mut Inner)) -> Self {
        change(Arc::get_mut(&mut self.inner).expect("configure the installer before registering it"));
        self
    }

    /// How the wizard looks: colors, font, corners, light or dark, and extra stylesheets.
    pub fn theme(self, theme: Theme) -> Self {
        self.configure(|inner| inner.theme = theme)
    }

    /// An SVG mark shown beside the application's name. It's trusted markup from your own code.
    pub fn logo(self, svg: &'static str) -> Self {
        self.configure(|inner| inner.logo = Some(svg))
    }

    /// Where the finished installation sends the visitor, `/` by default.
    /// The application's version, shown beside its name at the foot of every page, such as
    /// `env!("CARGO_PKG_VERSION")`.
    pub fn version(self, version: impl Into<String>) -> Self {
        let version = version.into();
        self.configure(|inner| inner.version = Some(version))
    }

    /// A line of the application's own at the foot of every page, such as a copyright notice.
    /// Write it in English: it is translated like the wizard's own text, and `:year` becomes the
    /// current year, as in `© :year Acme Inc.`
    pub fn footer(self, text: impl Into<String>) -> Self {
        let item = FooterItem {
            text: text.into(),
            url: None,
        };
        self.configure(|inner| inner.footer.push(item))
    }

    /// A link at the foot of every page, such as the documentation or support. The URL is
    /// absolute (`https://…`) or a path on this site (`/help`).
    pub fn footer_link(self, text: impl Into<String>, url: impl Into<String>) -> Self {
        let url = url.into();
        assert!(
            (url.starts_with("https://") || url.starts_with("http://") || url.starts_with('/'))
                && !url.starts_with("//")
                && !url.contains(['"', '\'', '<', '>', ' ', '\n']),
            "the setup wizard's footer link must be an http(s) URL or a path such as /help, not `{url}`"
        );
        let item = FooterItem {
            text: text.into(),
            url: Some(url),
        };
        self.configure(|inner| inner.footer.push(item))
    }

    pub fn home(self, path: impl Into<String>) -> Self {
        self.configure(|inner| inner.home = path.into())
    }

    /// Adds the database and migration steps, offering these drivers. The application must
    /// enable the matching `laravel-rust` database features.
    pub fn database(self, drivers: impl IntoIterator<Item = Driver>) -> Self {
        self.configure(|inner| inner.drivers = drivers.into_iter().collect())
    }

    /// Adds one of the application's steps, after the built-in ones.
    pub fn step(self, step: impl Step) -> Self {
        self.configure(|inner| inner.app_steps.push(Arc::new(step)))
    }

    /// Adds a step just before the step at `key`, such as `"database"`. The built-in keys are
    /// `requirements`, `database` and `migrations`.
    pub fn step_before(self, key: &'static str, step: impl Step) -> Self {
        self.configure(|inner| inner.placed.push((Placement::Before(key), Arc::new(step))))
    }

    /// Adds a step just after the step at `key`, such as `"migrations"`.
    pub fn step_after(self, key: &'static str, step: impl Step) -> Self {
        self.configure(|inner| inner.placed.push((Placement::After(key), Arc::new(step))))
    }

    /// Rewords the step at `key`, built-in or not, as in
    /// `.relabel("database", Labels::new().title("Storage"))`.
    pub fn relabel(self, key: &'static str, labels: Labels) -> Self {
        self.configure(|inner| {
            inner.labels.insert(key, labels);
        })
    }

    /// Adds a check to the requirements step, such as [`RequireHttps`].
    pub fn requirement(self, requirement: impl Requirement) -> Self {
        self.configure(|inner| inner.requirements.push(Arc::new(requirement)))
    }

    /// Decides where the finish page's button leads, such as a link that signs the first
    /// account in. See [`Handoff`].
    pub fn handoff(self, handoff: impl Handoff) -> Self {
        self.configure(|inner| inner.handoff = Some(Arc::new(handoff)))
    }

    /// Applies an [`Extension`], a bundle of the changes above.
    pub fn extend(self, extension: impl Extension) -> Self {
        extension.extend(self)
    }

    /// Adds a catalog of `{"English": "Translation"}` pairs for `locale`, such as the
    /// application's own `lang/id.json`, so its steps speak the visitor's language too.
    pub fn translations(self, locale: &str, json: &str) -> Self {
        self.configure(|inner| inner.translations.merge(locale, json))
    }

    /// The languages the wizard offers, as `(code, name)` pairs with each name in its own
    /// language, such as `("fr", "Français")`. The first is the default. English and Indonesian
    /// come with flags; give others one with [`flag`](Self::flag), or they show their code.
    pub fn locales<C: Into<String>, N: Into<String>>(self, locales: impl IntoIterator<Item = (C, N)>) -> Self {
        let locales: Vec<_> = locales
            .into_iter()
            .map(|(code, name)| (code.into(), name.into()))
            .collect();
        assert!(!locales.is_empty(), "the installer needs at least one locale");
        self.configure(|inner| inner.locales = locales)
    }

    /// The flag shown beside a language in the language menu, as an image URL such as
    /// `/images/flags/fr.svg`.
    pub fn flag(self, locale: &str, url: impl Into<String>) -> Self {
        let (locale, url) = (locale.to_owned(), url.into());
        self.configure(|inner| {
            inner.flags.insert(locale, url);
        })
    }

    /// Replaces how migrations run. By default the installer runs the application's own binary
    /// as `migrate --force`.
    pub fn migrate_with<F, Fut>(self, runner: F) -> Self
    where
        F: Fn(Vec<(String, String)>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        let runner: MigrationRunner = Arc::new(move |variables| Box::pin(runner(variables)));
        self.configure(|inner| inner.runner = Some(runner))
    }

    /// The `.env` file to edit, relative to the application's base path. Defaults to `.env`;
    /// `SETUPKIT_ENV_FILE` overrides it.
    pub fn env_file(self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        self.configure(|inner| inner.env_file_override = Some(path))
    }

    /// Where the installer keeps its token and its installed marker. Defaults to
    /// `storage/setupkit`; `SETUPKIT_STORAGE` overrides it.
    pub fn storage(self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        self.configure(|inner| inner.storage_override = Some(path))
    }

    /// Whether setup has finished.
    pub fn is_installed(&self) -> bool {
        self.inner.is_installed()
    }

    /// The token that unlocks the wizard, created on first use, such as for sending it somewhere
    /// other than the log.
    pub fn setup_token(&self) -> std::io::Result<String> {
        gate::token(&self.inner.runtime().storage)
    }
}

impl Inner {
    pub(crate) fn runtime(&self) -> &Runtime {
        self.runtime
            .get()
            .expect("the installer reads its configuration at startup")
    }

    /// The offered locale matching `code` in any letter case, such as `id` for `ID`.
    pub(crate) fn locale(&self, code: &str) -> Option<&str> {
        self.locales
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(code))
            .map(|(code, _)| code.as_str())
    }

    pub(crate) fn env_file(&self) -> &EnvFile {
        &self.runtime().env_file
    }

    pub(crate) fn is_installed(&self) -> bool {
        if self.installed.load(Ordering::Relaxed) {
            return true;
        }

        let installed = self
            .runtime
            .get()
            .is_some_and(|runtime| gate::lock_path(&runtime.storage).exists());
        if installed {
            self.installed.store(true, Ordering::Relaxed);
        }

        installed
    }

    pub(crate) fn mark_installed(&self) -> std::io::Result<()> {
        gate::lock(&self.runtime().storage, &self.name)?;
        self.installed.store(true, Ordering::Relaxed);

        Ok(())
    }

    /// Every step in order: the built-in ones, the application's, and those placed among them.
    pub(crate) fn steps(&self) -> Vec<Arc<dyn Step>> {
        self.arrange_steps().unwrap_or_else(|problem| panic!("{problem}"))
    }

    fn arrange_steps(&self) -> Result<Vec<Arc<dyn Step>>, String> {
        let mut steps: Vec<Arc<dyn Step>> = vec![Arc::new(steps::requirements::Requirements)];
        if !self.drivers.is_empty() {
            steps.push(Arc::new(steps::database::Database));
            steps.push(Arc::new(steps::migrations::Migrations));
        }
        steps.extend(self.app_steps.iter().cloned());

        extend::arrange(steps, &self.placed, &self.labels)
    }
}

fn resolve(base: &Path, path: Option<&PathBuf>, default: PathBuf) -> PathBuf {
    match path {
        Some(path) if path.is_absolute() => path.clone(),
        Some(path) => base.join(path),
        None => default,
    }
}

impl ServiceProvider for SetupKit {
    fn config(&self, config: &mut Config, env: &Env) {
        let inner = &self.inner;
        let base_path = config.app.base_path.clone();
        let enabled = env
            .get::<bool>("SETUPKIT_ENABLED")
            .unwrap_or(config.app.env != Environment::Testing);
        // The environment wins over the builder, so a deployment can move either file.
        let env_path = env
            .get::<PathBuf>("SETUPKIT_ENV_FILE")
            .or_else(|| inner.env_file_override.clone());
        let storage_path = env
            .get::<PathBuf>("SETUPKIT_STORAGE")
            .or_else(|| inner.storage_override.clone());
        let env_file = EnvFile::new(resolve(&base_path, env_path.as_ref(), base_path.join(".env")));
        let storage = resolve(&base_path, storage_path.as_ref(), config.app.storage_path("setupkit"));

        let installed = gate::lock_path(&storage).exists();
        let mut generated_key = false;
        let mut created_env_file = false;
        if enabled && !installed {
            // A fresh copy has no `.env` yet, so start from the example the way `key:generate` does.
            created_env_file = env_file.create_from(&base_path.join(".env.example")).unwrap_or(false);

            // Sessions and cookies need a key before the first page renders. A process the
            // installer starts, such as `migrate`, inherits the empty APP_KEY the server started
            // with, so it takes the key saved since then instead of replacing it with a new one.
            if config.app.key.as_deref().is_none_or(str::is_empty) {
                if let Some(saved) = env_file.get("APP_KEY").filter(|key| !key.is_empty()) {
                    config.app.key = Some(saved);
                } else {
                    let key = Encrypter::generate_key(config.app.cipher);
                    if env_file.set(&[("APP_KEY", &key)]).is_ok() {
                        config.app.key = Some(key);
                        generated_key = true;
                    }
                }
            }
        }

        let database_from_environment = std::env::var("DATABASE_URL")
            .is_ok_and(|value| !value.is_empty() && env_file.get("DATABASE_URL").as_deref() != Some(value.as_str()));

        let default = config.database.default.clone();
        if let Some(connection) = config.database.connections.get(&default) {
            *inner.connection.lock().unwrap_or_else(|error| error.into_inner()) = Some((default, connection.clone()));
        }

        let _ = inner.runtime.set(Runtime {
            enabled,
            env_file,
            storage,
            base_path,
            url: config.app.url.trim_end_matches('/').to_owned(),
            database_from_environment,
            generated_key,
            created_env_file,
        });
    }

    fn register(&self, app: &mut Registrar) {
        if !self.inner.runtime().enabled {
            return;
        }

        // A step placed beside a missing key is a mistake to catch at startup, not on a page.
        if let Err(problem) = self.inner.arrange_steps() {
            panic!("{problem}");
        }

        app.instance(self.clone());
        http::register(self, app);
        console::register(app);
    }

    async fn boot(&self, _app: &Container) -> laravel::Result<()> {
        let runtime = self.inner.runtime();
        if !runtime.enabled || self.inner.is_installed() {
            return Ok(());
        }

        if runtime.created_env_file {
            tracing::warn!(
                file = %runtime.env_file.path().display(),
                "The installer created .env from .env.example; restart the server so settings such as its port apply",
            );
        }
        if runtime.generated_key {
            tracing::info!(file = %runtime.env_file.path().display(), "The installer generated APP_KEY");
        }

        match gate::token(&runtime.storage) {
            Ok(token) => tracing::warn!(
                "{} isn't installed yet. Open {}/install and enter the setup token: {token}",
                self.inner.name,
                runtime.url,
            ),
            Err(error) => tracing::error!(
                %error,
                directory = %runtime.storage.display(),
                "The installer can't write its setup token; make the directory writable",
            ),
        }

        Ok(())
    }
}

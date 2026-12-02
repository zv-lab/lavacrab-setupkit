use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::SetupKit;
use crate::env_file::EnvFile;

/// One page of the wizard.
///
/// Steps hold no progress of their own: [`is_complete`](Step::is_complete) looks at the world, such
/// as whether the database answers or an account exists. So the wizard resumes anywhere, and an
/// application that was set up some other way counts as installed once every step is complete.
///
/// Text a step returns is English. The installer translates it into the visitor's language with
/// the catalogs given to [`SetupKit::translations`](crate::SetupKit::translations).
#[async_trait::async_trait]
pub trait Step: Send + Sync + 'static {
    /// The step's address, as in `/install/<key>`.
    fn key(&self) -> &'static str;

    fn title(&self) -> &'static str;

    fn description(&self) -> &'static str;

    /// The form the step asks the visitor to fill in.
    async fn fields(&self, _context: &Context) -> laravel::Result<Vec<Field>> {
        Ok(Vec::new())
    }

    /// Facts the step shows above its form, such as which requirements pass.
    async fn checks(&self, _context: &Context) -> laravel::Result<Vec<Check>> {
        Ok(Vec::new())
    }

    /// The label of the button that runs the step.
    fn action(&self) -> &'static str {
        "Continue"
    }

    /// What the toast says once the step has run, such as "Connected to the database". `:step`
    /// becomes the step's title.
    fn done(&self) -> &'static str {
        ":step saved"
    }

    async fn is_complete(&self, context: &Context) -> laravel::Result<bool>;

    /// Does the step's work with what the visitor submitted.
    async fn run(&self, context: &Context, input: &Input) -> Result<(), Rejection>;
}

/// What a step can reach while it runs.
pub struct Context {
    pub(crate) installer: SetupKit,
    pub(crate) locale: String,
    /// The names of the application's migrations.
    pub(crate) migrations: Vec<&'static str>,
    pub(crate) secure: bool,
    pub(crate) host: String,
}

impl Context {
    /// The language the visitor picked on the welcome page, such as `en`.
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// The application's `.env` file.
    pub fn env_file(&self) -> &EnvFile {
        self.installer.inner.env_file()
    }

    /// The languages the installer offers, as `(code, name)` pairs.
    pub fn locales(&self) -> Vec<(String, String)> {
        self.installer.inner.locales.clone()
    }

    pub fn translate(&self, text: &str) -> String {
        self.installer
            .inner
            .translations
            .translate(&self.locale, text, &BTreeMap::new())
    }

    /// Whether the visitor reached the wizard over HTTPS.
    pub fn is_secure(&self) -> bool {
        self.secure
    }

    /// The host the visitor reached the wizard at, such as `example.com:8080`.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Whether the visitor is setting up on this computer, through `localhost` or a loopback
    /// address.
    pub fn is_local(&self) -> bool {
        let name = match self.host.rsplit_once(':') {
            Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) && !name.ends_with(':') => name,
            _ => self.host.as_str(),
        };
        let name = name.trim_start_matches('[').trim_end_matches(']');

        name.eq_ignore_ascii_case("localhost")
            || name.to_ascii_lowercase().ends_with(".localhost")
            || name.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }

    /// Records that the visitor made a choice that leaves nothing else behind, such as turning
    /// down demo data, so a step can count as complete. `name` is letters, digits, `-` and `_`.
    pub fn remember(&self, name: &str) -> std::io::Result<()> {
        let path = self.choice_path(name);
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        std::fs::write(path, b"")
    }

    /// Whether [`remember`](Self::remember) recorded `name`.
    pub fn remembers(&self, name: &str) -> bool {
        self.choice_path(name).exists()
    }

    fn choice_path(&self, name: &str) -> std::path::PathBuf {
        assert!(
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "a remembered choice is named with letters, digits, `-` and `_`, not `{name}`"
        );
        self.installer.inner.runtime().storage.join("choices").join(name)
    }
}

/// A form field.
#[derive(Debug, Clone, Serialize)]
pub struct Field {
    pub(crate) name: &'static str,
    pub(crate) label: &'static str,
    pub(crate) kind: FieldKind,
    pub(crate) value: String,
    pub(crate) help: Option<&'static str>,
    pub(crate) required: bool,
    pub(crate) autocomplete: Option<&'static str>,
    pub(crate) options: Vec<(String, String)>,
    pub(crate) width: Width,
}

/// How much of the form's row a field takes. Fields share a row when they fit together, such as a
/// wide host beside a narrow port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Width {
    #[default]
    Full,
    /// Two thirds of the row.
    Wide,
    Half,
    /// One third of the row.
    Narrow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Text,
    Email,
    Password,
    Number,
    Select,
    /// A box to tick, such as opting into demo data. Its value is `1` when ticked.
    Checkbox,
}

impl Field {
    fn new(kind: FieldKind, name: &'static str, label: &'static str) -> Self {
        Self {
            name,
            label,
            kind,
            value: String::new(),
            help: None,
            required: true,
            autocomplete: None,
            options: Vec::new(),
            width: Width::Full,
        }
    }

    pub fn text(name: &'static str, label: &'static str) -> Self {
        Self::new(FieldKind::Text, name, label)
    }

    pub fn email(name: &'static str, label: &'static str) -> Self {
        Self::new(FieldKind::Email, name, label).autocomplete("email")
    }

    /// A password, which is never sent back to the browser.
    pub fn password(name: &'static str, label: &'static str) -> Self {
        Self::new(FieldKind::Password, name, label).autocomplete("new-password")
    }

    pub fn number(name: &'static str, label: &'static str) -> Self {
        Self::new(FieldKind::Number, name, label)
    }

    /// A box to tick, unticked unless [`checked`](Self::checked). Read it with
    /// [`Input::checked`].
    pub fn checkbox(name: &'static str, label: &'static str) -> Self {
        Self::new(FieldKind::Checkbox, name, label).optional()
    }

    /// Ticks a checkbox from the start.
    pub fn checked(self, checked: bool) -> Self {
        self.value(if checked { "1" } else { "" })
    }

    /// A choice between `(value, label)` options; labels are translated.
    pub fn select<V: Into<String>, L: Into<String>>(
        name: &'static str,
        label: &'static str,
        options: impl IntoIterator<Item = (V, L)>,
    ) -> Self {
        let mut field = Self::new(FieldKind::Select, name, label);
        field.options = options
            .into_iter()
            .map(|(value, label)| (value.into(), label.into()))
            .collect();
        field
    }

    /// The value the field starts with.
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    pub fn help(mut self, help: &'static str) -> Self {
        self.help = (!help.is_empty()).then_some(help);
        self
    }

    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    pub fn autocomplete(mut self, autocomplete: &'static str) -> Self {
        self.autocomplete = Some(autocomplete);
        self
    }

    /// How much of the row the field takes; see [`Width`].
    pub fn width(mut self, width: Width) -> Self {
        self.width = width;
        self
    }

    pub fn name(&self) -> &'static str {
        self.name
    }
}

/// A fact a step shows, such as one requirement and whether it's met.
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub(crate) label: String,
    pub(crate) detail: Option<String>,
    pub(crate) state: CheckState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckState {
    Passed,
    Failed,
    /// Work the step itself will do, such as migrations that haven't run yet.
    Pending,
}

impl Check {
    /// A check that passes or fails. `label` is English and gets translated.
    pub fn new(label: impl Into<String>, passed: bool) -> Self {
        Self {
            label: label.into(),
            detail: None,
            state: if passed { CheckState::Passed } else { CheckState::Failed },
        }
    }

    /// Something the step will take care of when it runs, rather than a problem to fix.
    pub fn pending(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: None,
            state: CheckState::Pending,
        }
    }

    /// Extra text under the label, shown as written.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// What the visitor submitted, after the framework trimmed it.
#[derive(Debug, Clone, Default)]
pub struct Input {
    values: HashMap<String, String>,
}

impl Input {
    pub(crate) fn new(values: HashMap<String, String>) -> Self {
        Self { values }
    }

    /// A field's value, or an empty string when the field was left out.
    pub fn get(&self, name: &str) -> &str {
        self.values.get(name).map_or("", String::as_str)
    }

    /// Whether a checkbox was ticked.
    pub fn checked(&self, name: &str) -> bool {
        !matches!(self.get(name), "" | "0")
    }

    /// A field's value, rejecting the step when it's empty.
    pub fn required(&self, name: &'static str) -> Result<&str, Rejection> {
        match self.get(name) {
            "" => Err(Rejection::field(name, "This field is required.")),
            value => Ok(value),
        }
    }
}

/// Why a step couldn't run. Messages are English and get translated; `:name` placeholders are
/// filled from [`with`](Rejection::with).
#[derive(Debug, Clone, Default)]
pub struct Rejection {
    pub(crate) message: Option<String>,
    pub(crate) fields: BTreeMap<&'static str, String>,
    pub(crate) params: BTreeMap<String, String>,
    pub(crate) detail: Option<String>,
}

impl Rejection {
    /// A problem with the whole step.
    pub fn message(message: impl Into<String>) -> Self {
        Self {
            message: Some(message.into()),
            ..Self::default()
        }
    }

    /// A problem with one field.
    pub fn field(name: &'static str, message: impl Into<String>) -> Self {
        Self::default().and_field(name, message)
    }

    pub fn and_field(mut self, name: &'static str, message: impl Into<String>) -> Self {
        self.fields.insert(name, message.into());
        self
    }

    pub fn with(mut self, name: impl Into<String>, value: impl ToString) -> Self {
        self.params.insert(name.into(), value.to_string());
        self
    }

    /// Technical text shown as written under the message, such as a driver's error.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

impl From<laravel::Error> for Rejection {
    fn from(error: laravel::Error) -> Self {
        Self::message("Something went wrong.").detail(error.to_string())
    }
}

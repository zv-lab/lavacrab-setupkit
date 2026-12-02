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

/// A form field. Each kind is drawn by its own view, `setupkit::fields.<view>`, which an
/// application can replace; [`Field::custom`] draws one with a view of the application's.
#[derive(Debug, Clone, Serialize)]
pub struct Field {
    pub(crate) name: &'static str,
    pub(crate) label: &'static str,
    pub(crate) kind: FieldKind,
    pub(crate) value: String,
    pub(crate) help: Option<&'static str>,
    pub(crate) required: bool,
    pub(crate) autocomplete: Option<&'static str>,
    pub(crate) options: Vec<Choice>,
    pub(crate) width: Width,
    pub(crate) placeholder: Option<&'static str>,
    pub(crate) class: Option<String>,
    pub(crate) rows: u8,
    pub(crate) attributes: Vec<(String, String)>,
    pub(crate) view: Option<String>,
}

/// One option of a select or a radio group. Labels and hints are English and get translated.
#[derive(Debug, Clone, Serialize)]
pub struct Choice {
    pub(crate) value: String,
    pub(crate) label: String,
    pub(crate) hint: Option<String>,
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
    Url,
    /// Several lines of text.
    Textarea,
    Select,
    /// A choice shown all at once, each option with an optional hint.
    Radio,
    /// A box to tick, such as opting into demo data. Its value is `1` when ticked.
    Checkbox,
    /// Drawn by a view of the application's; see [`Field::custom`].
    Custom,
}

impl FieldKind {
    /// The view that draws the control, inside the label, help and error every field shares.
    pub(crate) fn view(self) -> &'static str {
        match self {
            FieldKind::Text | FieldKind::Email | FieldKind::Password | FieldKind::Number | FieldKind::Url => {
                "setupkit::fields.input"
            }
            FieldKind::Textarea => "setupkit::fields.textarea",
            FieldKind::Select => "setupkit::fields.select",
            FieldKind::Radio => "setupkit::fields.radio",
            FieldKind::Checkbox => "setupkit::fields.checkbox",
            FieldKind::Custom => "",
        }
    }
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
            placeholder: None,
            class: None,
            rows: 4,
            attributes: Vec::new(),
            view: None,
        }
    }

    fn with_options<V: Into<String>, L: Into<String>>(mut self, options: impl IntoIterator<Item = (V, L)>) -> Self {
        self.options = options
            .into_iter()
            .map(|(value, label)| Choice {
                value: value.into(),
                label: label.into(),
                hint: None,
            })
            .collect();
        self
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

    pub fn url(name: &'static str, label: &'static str) -> Self {
        Self::new(FieldKind::Url, name, label).autocomplete("url")
    }

    /// Several lines of text; see [`rows`](Self::rows).
    pub fn textarea(name: &'static str, label: &'static str) -> Self {
        Self::new(FieldKind::Textarea, name, label)
    }

    /// A choice between `(value, label)` options in a drop-down; labels are translated.
    pub fn select<V: Into<String>, L: Into<String>>(
        name: &'static str,
        label: &'static str,
        options: impl IntoIterator<Item = (V, L)>,
    ) -> Self {
        Self::new(FieldKind::Select, name, label).with_options(options)
    }

    /// A choice between `(value, label)` options, all shown at once. Give an option a line of
    /// explanation with [`hint`](Self::hint).
    pub fn radio<V: Into<String>, L: Into<String>>(
        name: &'static str,
        label: &'static str,
        options: impl IntoIterator<Item = (V, L)>,
    ) -> Self {
        Self::new(FieldKind::Radio, name, label).with_options(options)
    }

    /// A field drawn by one of the application's views, such as `install.color` for
    /// `resources/views/install/color.html`. The view receives `field` (its `name`, `label`,
    /// `value`, `options`, `placeholder`, `attributes` and `error`) and `id`, the control's id,
    /// and goes inside the label, help and error every field shares.
    pub fn custom(name: &'static str, label: &'static str, view: impl Into<String>) -> Self {
        let mut field = Self::new(FieldKind::Custom, name, label);
        field.view = Some(view.into());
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

    /// Grey text shown while the field is empty; it gets translated.
    pub fn placeholder(mut self, placeholder: &'static str) -> Self {
        self.placeholder = Some(placeholder);
        self
    }

    /// The visible height of a textarea, in lines. Defaults to 4.
    pub fn rows(mut self, rows: u8) -> Self {
        self.rows = rows.max(1);
        self
    }

    /// One more class on the field's wrapper, for styling it apart from the others.
    pub fn class(mut self, class: impl Into<String>) -> Self {
        let class = class.into();
        assert!(
            class
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ')),
            "a field's class is letters, digits, `-`, `_` and spaces, not `{class}`"
        );
        self.class = Some(class);
        self
    }

    /// An HTML attribute for the control, such as `("maxlength", "60")`, `("pattern", "[a-z]+")`
    /// or `("data-mask", "phone")`. Values are escaped; event handlers such as `onclick` are
    /// refused.
    pub fn attribute(mut self, name: &str, value: impl Into<String>) -> Self {
        assert!(
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'))
                && !name.to_ascii_lowercase().starts_with("on"),
            "a field attribute is a plain HTML name without event handlers, not `{name}`"
        );
        self.attributes.push((name.to_ascii_lowercase(), value.into()));
        self
    }

    /// A line under one option of a radio group, such as what choosing it means.
    pub fn hint(mut self, value: &str, hint: impl Into<String>) -> Self {
        let hint = hint.into();
        match self.options.iter_mut().find(|choice| choice.value == value) {
            Some(choice) => choice.hint = Some(hint),
            None => panic!("field `{}` has no option `{value}` to give a hint", self.name),
        }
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

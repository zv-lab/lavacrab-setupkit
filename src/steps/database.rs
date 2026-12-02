use std::time::Duration;

use laravel::config::database::ConnectionConfig;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use crate::{Check, Context, Field, Inner, Input, Rejection, Step, Width};

/// A database the installer can set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    Postgres,
    MySql,
    Sqlite,
}

impl Driver {
    /// The connection's name, as `DB_CONNECTION` spells it.
    pub fn connection(self) -> &'static str {
        match self {
            Driver::Postgres => "postgres",
            Driver::MySql => "mysql",
            Driver::Sqlite => "sqlite",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Driver::Postgres => "PostgreSQL",
            Driver::MySql => "MySQL / MariaDB",
            Driver::Sqlite => "SQLite",
        }
    }

    fn scheme(self) -> &'static str {
        match self {
            Driver::Postgres => "postgres",
            Driver::MySql => "mysql",
            Driver::Sqlite => "sqlite",
        }
    }

    fn default_port(self) -> &'static str {
        match self {
            Driver::Postgres => "5432",
            Driver::MySql => "3306",
            Driver::Sqlite => "",
        }
    }

    fn from_scheme(scheme: &str) -> Option<Self> {
        match scheme {
            "postgres" | "postgresql" => Some(Driver::Postgres),
            "mysql" | "mariadb" => Some(Driver::MySql),
            "sqlite" => Some(Driver::Sqlite),
            _ => None,
        }
    }
}

/// The parts of a database URL that the form edits. The password never leaves the server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Credentials {
    driver: Option<Driver>,
    host: String,
    port: String,
    database: String,
    username: String,
    password: String,
}

/// Everything but letters, digits and `-._~` is escaped, so any password fits in the URL.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

impl Credentials {
    fn url(&self, driver: Driver) -> String {
        if driver == Driver::Sqlite {
            return format!("sqlite://{}?mode=rwc", self.database);
        }

        let mut url = format!("{}://", driver.scheme());
        if !self.username.is_empty() {
            url.push_str(&utf8_percent_encode(&self.username, COMPONENT).to_string());
            if !self.password.is_empty() {
                url.push(':');
                url.push_str(&utf8_percent_encode(&self.password, COMPONENT).to_string());
            }
            url.push('@');
        }
        url.push_str(&self.host);
        if !self.port.is_empty() {
            url.push(':');
            url.push_str(&self.port);
        }
        url.push('/');
        url.push_str(&utf8_percent_encode(&self.database, COMPONENT).to_string());

        url
    }

    fn parse(url: &str) -> Self {
        let decode = |text: &str| percent_decode_str(text).decode_utf8_lossy().into_owned();
        let Some((scheme, rest)) = url.split_once("://") else {
            return Self::default();
        };
        let driver = Driver::from_scheme(scheme);
        let rest = rest.split(['?', '#']).next().unwrap_or_default();

        if driver == Some(Driver::Sqlite) {
            return Self {
                driver,
                database: rest.to_owned(),
                ..Self::default()
            };
        }

        let (authority, database) = rest.split_once('/').unwrap_or((rest, ""));
        let (user_info, address) = authority.rsplit_once('@').unwrap_or(("", authority));
        let (username, password) = user_info.split_once(':').unwrap_or((user_info, ""));
        let (host, port) = match address.rsplit_once(':') {
            Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => (host, port),
            _ => (address, ""),
        };

        Self {
            driver,
            host: host.to_owned(),
            port: port.to_owned(),
            database: decode(database),
            username: decode(username),
            password: decode(password),
        }
    }
}

/// Connects with a short timeout and asks the database for `SELECT 1`.
pub(crate) async fn ping(connection: &ConnectionConfig) -> laravel::Result<()> {
    let mut probe = connection.clone();
    probe.acquire_timeout = Duration::from_secs(5).into();
    probe.max_connections = 1;
    probe.read = None;
    probe.write = None;

    let connection = laravel::db::manager().connect(probe)?;
    connection.query("SELECT 1").select().await?;

    Ok(())
}

/// The error with each underlying cause, such as which database doesn't exist.
fn describe(error: &laravel::Error) -> String {
    let mut text = String::new();
    for cause in error.chain() {
        let cause = tidy(&cause.to_string());
        if !cause.is_empty() && !text.contains(&cause) {
            text = if text.is_empty() {
                cause
            } else {
                format!("{text}: {cause}")
            };
        }
    }

    text
}

/// A driver's error without the pool's wrapping and the server's source line, which say nothing
/// to someone setting up.
fn tidy(text: &str) -> String {
    let mut text = text.trim();
    for wrapper in ["error returned from database: ", "error communicating with database: "] {
        if let Some(start) = text.find(wrapper) {
            text = &text[start + wrapper.len()..];
        }
    }
    if let Some(start) = text.find("couldn't acquire a connection to database")
        && let Some(end) = text[start..].find(": ")
    {
        text = &text[start + end + 2..];
    }
    let text = match text.rfind(" at line ") {
        Some(at) if text[at + 9..].chars().all(|c| c.is_ascii_digit()) => &text[..at],
        _ => text,
    };

    text.trim().to_owned()
}

/// Why connecting failed, pointed at the field to fix when the driver says which.
fn rejection(error: &laravel::Error, credentials: &Credentials, driver: Driver) -> Rejection {
    let detail = describe(error);
    let text = detail.to_lowercase();
    let port = if credentials.port.is_empty() {
        driver.default_port().to_string()
    } else {
        credentials.port.clone()
    };

    if text.contains("password authentication failed") || text.contains("access denied for user") {
        Rejection::field("password", "The server turned down this username and password.")
    } else if text.contains("no password") {
        Rejection::field("password", "The server wants a password for this user.")
    } else if text.contains("role") && text.contains("does not exist") {
        Rejection::field("username", "There's no user called :username on this server.")
            .with("username", &credentials.username)
    } else if (text.contains("database") && text.contains("does not exist")) || text.contains("unknown database") {
        Rejection::field(
            "database",
            "There's no database called :database on this server. Create it first, or check the name.",
        )
        .with("database", &credentials.database)
    } else if [
        "refused",
        "timed out",
        "lookup address",
        "not known",
        "no such host",
        "unreachable",
    ]
    .iter()
    .any(|sign| text.contains(sign))
    {
        Rejection::field(
            "host",
            "Nothing answered at :host::port. Check the host and port, and that the database server is running.",
        )
        .with("host", &credentials.host)
        .with("port", port)
    } else {
        Rejection::message("Couldn't connect with these details.").detail(detail)
    }
}

/// The connection the application uses now: the one it started with, or the one setup chose.
pub(crate) fn current(inner: &Inner) -> Option<(String, ConnectionConfig)> {
    inner
        .connection
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

pub(crate) struct Database;

impl Database {
    fn saved(context: &Context) -> Credentials {
        context
            .env_file()
            .get("DATABASE_URL")
            .map(|url| Credentials::parse(&url))
            .unwrap_or_default()
    }
}

#[async_trait::async_trait]
impl Step for Database {
    fn key(&self) -> &'static str {
        "database"
    }

    fn title(&self) -> &'static str {
        "Database"
    }

    fn description(&self) -> &'static str {
        "Point the application at an empty database you have already created. The next step adds its tables."
    }

    fn action(&self) -> &'static str {
        "Connect"
    }

    fn done(&self) -> &'static str {
        "Connected to the database"
    }

    async fn fields(&self, context: &Context) -> laravel::Result<Vec<Field>> {
        let inner = &context.installer.inner;
        if inner.runtime().database_from_environment {
            return Ok(Vec::new());
        }

        let saved = Self::saved(context);
        let driver = saved
            .driver
            .filter(|driver| inner.drivers.contains(driver))
            .unwrap_or(inner.drivers[0]);
        let servers = inner.drivers.iter().any(|driver| *driver != Driver::Sqlite);

        let mut fields = Vec::new();
        if inner.drivers.len() > 1 {
            fields.push(
                Field::select(
                    "driver",
                    "Database type",
                    inner.drivers.iter().map(|driver| (driver.connection(), driver.label())),
                )
                .value(driver.connection()),
            );
        }
        if servers {
            fields.push(
                Field::text("host", "Host")
                    .value(if saved.host.is_empty() {
                        "127.0.0.1".to_owned()
                    } else {
                        saved.host
                    })
                    .autocomplete("off")
                    .width(Width::Wide),
            );
            fields.push(
                Field::number("port", "Port")
                    .value(if saved.port.is_empty() {
                        driver.default_port().to_owned()
                    } else {
                        saved.port
                    })
                    .optional()
                    .width(Width::Narrow),
            );
        }
        fields.push(
            Field::text("database", "Database name")
                .value(saved.database)
                .help(match (servers, inner.drivers.contains(&Driver::Sqlite)) {
                    (true, true) => "For SQLite, the path of the database file.",
                    (false, _) => "The path of the database file, created if it doesn't exist.",
                    (true, false) => "",
                })
                .autocomplete("off"),
        );
        if servers {
            let has_password = !saved.password.is_empty();
            fields.push(
                Field::text("username", "Username")
                    .value(saved.username)
                    .autocomplete("username")
                    .width(Width::Half),
            );
            fields.push(
                Field::password("password", "Password")
                    .optional()
                    .autocomplete("current-password")
                    .width(Width::Half)
                    .help(if has_password {
                        "Left empty, the saved password is kept."
                    } else {
                        ""
                    }),
            );
        }

        Ok(fields)
    }

    async fn checks(&self, context: &Context) -> laravel::Result<Vec<Check>> {
        let inner = &context.installer.inner;
        let Some((_, connection)) = current(inner) else {
            return Ok(Vec::new());
        };

        let mut checks = Vec::new();
        if inner.runtime().database_from_environment {
            checks.push(Check::new(
                "The server's environment sets DATABASE_URL, so it can't be changed here",
                true,
            ));
        }
        checks.push(match ping(&connection).await {
            Ok(()) => Check::new("The database answers", true),
            Err(error) => Check::new("The database doesn't answer yet", false).detail(describe(&error)),
        });

        Ok(checks)
    }

    async fn is_complete(&self, context: &Context) -> laravel::Result<bool> {
        Ok(match current(&context.installer.inner) {
            Some((_, connection)) => ping(&connection).await.is_ok(),
            None => false,
        })
    }

    async fn run(&self, context: &Context, input: &Input) -> Result<(), Rejection> {
        let inner = &context.installer.inner;
        let runtime = inner.runtime();

        if runtime.database_from_environment {
            let (_, connection) = current(inner).ok_or_else(|| Rejection::message("No database is configured."))?;
            return ping(&connection)
                .await
                .map_err(|error| Rejection::message("The database doesn't answer yet").detail(describe(&error)));
        }

        let driver = match input.get("driver") {
            "" => inner.drivers[0],
            chosen => inner
                .drivers
                .iter()
                .copied()
                .find(|driver| driver.connection() == chosen)
                .ok_or_else(|| Rejection::field("driver", "Choose one of the listed databases."))?,
        };

        let mut credentials = Credentials {
            driver: Some(driver),
            database: input.required("database")?.to_owned(),
            ..Credentials::default()
        };
        if driver != Driver::Sqlite {
            credentials.host = input.required("host")?.to_owned();
            credentials.port = input.get("port").to_owned();
            credentials.username = input.required("username")?.to_owned();
            credentials.password = match input.get("password") {
                "" => Self::saved(context).password,
                password => password.to_owned(),
            };
            if !credentials.port.is_empty() && credentials.port.parse::<u16>().is_err() {
                return Err(
                    Rejection::field("port", "Enter a port number such as :port.").with("port", driver.default_port())
                );
            }
        }

        let url = credentials.url(driver);
        let connection = ConnectionConfig::new(url.clone());
        ping(&connection)
            .await
            .map_err(|error| rejection(&error, &credentials, driver))?;

        let name = driver.connection();
        runtime
            .env_file
            .set(&[("DB_CONNECTION", name), ("DATABASE_URL", &url)])
            .map_err(|error| Rejection::message("The environment file can't be written.").detail(error.to_string()))?;

        // The running server switches now; the next start reads the same settings from `.env`.
        let manager = laravel::db::manager();
        manager.add_connection(name, connection.clone());
        manager.set_default_connection(name);
        *inner.connection.lock().unwrap_or_else(|error| error.into_inner()) = Some((name.to_owned(), connection));

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Credentials, Driver};

    #[test]
    fn urls_escape_credentials_and_parse_back() {
        let credentials = Credentials {
            driver: Some(Driver::Postgres),
            host: "db.internal".into(),
            port: "5433".into(),
            database: "crab hunt".into(),
            username: "app".into(),
            password: "p@ss:w/rd?#".into(),
        };

        let url = credentials.url(Driver::Postgres);
        assert_eq!(url, "postgres://app:p%40ss%3Aw%2Frd%3F%23@db.internal:5433/crab%20hunt");
        assert_eq!(Credentials::parse(&url), credentials);
    }

    #[test]
    fn driver_errors_lose_their_wrapping() {
        assert_eq!(
            super::tidy(
                "couldn't acquire a connection to database `on-demand`: error returned from database: database \"nope\" does not exist at line 1014"
            ),
            "database \"nope\" does not exist"
        );
        assert_eq!(
            super::tidy("Connection refused (os error 111)"),
            "Connection refused (os error 111)"
        );
    }

    #[test]
    fn sqlite_urls_hold_a_path() {
        let credentials = Credentials {
            driver: Some(Driver::Sqlite),
            database: "storage/app.sqlite".into(),
            ..Credentials::default()
        };

        assert_eq!(credentials.url(Driver::Sqlite), "sqlite://storage/app.sqlite?mode=rwc");
        assert_eq!(Credentials::parse("sqlite://storage/app.sqlite?mode=rwc"), credentials);
    }
}

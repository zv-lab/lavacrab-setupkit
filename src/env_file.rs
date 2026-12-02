use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The application's `.env` file, edited in place so its comments and order survive.
#[derive(Debug, Clone)]
pub struct EnvFile {
    path: PathBuf,
}

impl EnvFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The value a line in the file assigns to `key`, unquoted.
    pub fn get(&self, key: &str) -> Option<String> {
        let contents = fs::read_to_string(&self.path).ok()?;

        contents.lines().rev().find_map(|line| value_of(line, key))
    }

    /// Whether the file exists, or could be created, and can be written.
    pub fn is_writable(&self) -> bool {
        fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.path)
            .is_ok()
    }

    /// Creates the file from `example` when it doesn't exist yet, and says whether it did.
    pub fn create_from(&self, example: &Path) -> io::Result<bool> {
        if self.path.exists() {
            return Ok(false);
        }

        let contents = match fs::read_to_string(example) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        fs::write(&self.path, contents)?;

        Ok(true)
    }

    /// Sets each variable: replacing the line that assigns it, or adding a line at the end.
    pub fn set(&self, variables: &[(&str, &str)]) -> io::Result<()> {
        for (key, value) in variables {
            if !is_valid_key(key) || value.contains(['\n', '\r', '\0']) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("`{key}` can't be written to the environment file"),
                ));
            }
        }

        let contents = match fs::read_to_string(&self.path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };

        let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
        for (key, value) in variables {
            let line = format!("{key}={}", quote(value));
            match lines.iter().rposition(|existing| value_of(existing, key).is_some()) {
                Some(index) => lines[index] = line,
                None => lines.push(line),
            }
        }

        let mut output = lines.join("\n");
        output.push('\n');

        fs::write(&self.path, output)
    }
}

fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !key.starts_with(|c: char| c.is_ascii_digit())
}

/// What `line` assigns to `key`, if it assigns that key at all.
fn value_of(line: &str, key: &str) -> Option<String> {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    let rest = line.strip_prefix(key)?.trim_start();
    let value = rest.strip_prefix('=')?.trim();

    Some(unquote(value))
}

fn unquote(value: &str) -> String {
    if let Some(inner) = value.strip_prefix('\'').and_then(|value| value.strip_suffix('\'')) {
        return inner.to_owned();
    }

    if let Some(inner) = value.strip_prefix('"').and_then(|value| value.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\'
                && let Some(next) = chars.next()
            {
                out.push(next);
            } else {
                out.push(c);
            }
        }
        return out;
    }

    // An unquoted value ends at a comment.
    value.split(" #").next().unwrap_or(value).trim().to_owned()
}

/// Leaves plain values bare, and double-quotes the rest with `\`, `"` and `$` escaped, which
/// dotenv reads back verbatim.
fn quote(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/@%+=,?&".contains(c));
    if plain {
        return value.to_owned();
    }

    let mut out = String::from("\"");
    for c in value.chars() {
        if matches!(c, '\\' | '"' | '$') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');

    out
}

#[cfg(test)]
mod tests {
    use super::{EnvFile, quote, unquote, value_of};

    fn scratch(name: &str) -> EnvFile {
        let dir = std::env::temp_dir().join(format!("setupkit-env-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = EnvFile::new(dir.join(".env"));
        let _ = std::fs::remove_file(file.path());
        file
    }

    #[test]
    fn setting_keeps_comments_and_order_and_replaces_in_place() {
        let file = scratch("order");
        std::fs::write(
            file.path(),
            "# App\nAPP_NAME=Old\n\n# Database\nDATABASE_URL=\nCACHE=file\n",
        )
        .unwrap();

        file.set(&[
            ("DATABASE_URL", "postgres://app:s%40cret@db:5432/app"),
            ("APP_KEY", "base64:abc="),
        ])
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(file.path()).unwrap(),
            "# App\nAPP_NAME=Old\n\n# Database\nDATABASE_URL=postgres://app:s%40cret@db:5432/app\nCACHE=file\nAPP_KEY=base64:abc=\n"
        );
        assert_eq!(file.get("APP_KEY").as_deref(), Some("base64:abc="));
    }

    #[test]
    fn values_with_spaces_and_symbols_survive_a_round_trip() {
        for value in ["My Bug Tracker", "a \"quoted\" $HOME \\path", "", "#hash"] {
            let line = format!("KEY={}", quote(value));
            assert_eq!(value_of(&line, "KEY").as_deref(), Some(value), "{line}");
        }
    }

    #[test]
    fn a_similar_key_is_not_a_match() {
        assert_eq!(value_of("APP_KEY_OLD=1", "APP_KEY"), None);
        assert_eq!(value_of("export APP_KEY = 'x'", "APP_KEY").as_deref(), Some("x"));
        assert_eq!(unquote("value # comment"), "value");
    }

    #[test]
    fn line_breaks_are_refused() {
        let file = scratch("breaks");
        assert!(file.set(&[("APP_NAME", "a\nINJECTED=1")]).is_err());
        assert!(file.set(&[("BAD KEY", "x")]).is_err());
    }
}

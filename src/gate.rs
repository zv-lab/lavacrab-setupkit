//! The setup token that guards the wizard, and the marker that ends it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) fn lock_path(storage: &Path) -> PathBuf {
    storage.join("installed.json")
}

fn token_path(storage: &Path) -> PathBuf {
    storage.join("setup-token")
}

/// The setup token, created on first use, such as `K7QF2-9XWPA-M3D8R-TZ5HN`.
pub(crate) fn token(storage: &Path) -> io::Result<String> {
    let path = token_path(storage);
    if let Ok(token) = fs::read_to_string(&path) {
        let token = token.trim();
        if !token.is_empty() {
            return Ok(token.to_owned());
        }
    }

    // Uppercase letters and digits without look-alikes, about 100 bits in all.
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let random = laravel::str::random(20);
    let token = random
        .bytes()
        .enumerate()
        .flat_map(|(index, byte)| {
            let separator = (index > 0 && index % 5 == 0).then_some('-');
            separator.into_iter().chain(std::iter::once(char::from(
                ALPHABET[usize::from(byte) % ALPHABET.len()],
            )))
        })
        .collect::<String>();

    prepare(storage)?;
    write_private(&path, &token)?;

    Ok(token)
}

/// Creates the directory, keeping its secrets out of version control.
fn prepare(storage: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(storage)?;
    let ignore = storage.join(".gitignore");
    if !ignore.exists() {
        fs::write(
            ignore, "*
",
        )?;
    }

    Ok(())
}

/// Writes a file only its owner can read, so other users on a shared host can't see the token.
fn write_private(path: &Path, contents: &str) -> io::Result<()> {
    use std::io::Write;

    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);

    options.open(path)?.write_all(contents.as_bytes())
}

/// Whether `given` is the setup token, ignoring case, spaces and dashes.
pub(crate) fn verify(storage: &Path, given: &str) -> bool {
    let Ok(expected) = fs::read_to_string(token_path(storage)) else {
        return false;
    };

    let normalize = |text: &str| -> Vec<u8> {
        text.bytes()
            .filter(|byte| byte.is_ascii_alphanumeric())
            .map(|byte| byte.to_ascii_uppercase())
            .collect()
    };
    let (expected, given) = (normalize(&expected), normalize(given));

    !expected.is_empty() && constant_time_eq(&expected, &given)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }

    a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// Marks the application installed and forgets the token.
pub(crate) fn lock(storage: &Path, name: &str) -> io::Result<()> {
    prepare(storage)?;
    let marker = serde_json::json!({
        "application": name,
        "installed_at": laravel::now().to_string(),
        "setupkit": env!("CARGO_PKG_VERSION"),
    });
    fs::write(lock_path(storage), format!("{marker:#}\n"))?;

    match fs::remove_file(token_path(storage)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{token, verify};

    #[test]
    fn the_token_is_stable_and_checked_loosely() {
        let storage = std::env::temp_dir().join(format!("setupkit-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&storage);

        let issued = token(&storage).unwrap();
        assert_eq!(issued.len(), 23, "{issued}");
        assert_eq!(token(&storage).unwrap(), issued);

        assert!(verify(&storage, &issued));
        assert!(verify(&storage, &issued.replace('-', " ").to_lowercase()));
        assert!(!verify(&storage, "WRONG-TOKEN"));
        assert!(!verify(&storage, ""));

        let _ = std::fs::remove_dir_all(&storage);
    }
}

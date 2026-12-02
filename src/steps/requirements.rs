use std::fs;

use crate::{Check, CheckState, Context, Input, Rejection, Step};

/// What the server needs before setup can write anything.
pub(crate) struct Requirements;

impl Requirements {
    /// The built-in checks, then the application's own.
    async fn checks_for(context: &Context) -> Vec<Check> {
        let mut checks = Self::built_in(context);
        for requirement in &context.installer.inner.requirements {
            checks.push(match requirement.check(context).await {
                Ok(check) => check,
                Err(error) => Check::new("A requirement couldn't be checked", false).detail(error.to_string()),
            });
        }

        checks
    }

    fn built_in(context: &Context) -> Vec<Check> {
        let runtime = context.installer.inner.runtime();
        let env_file = &runtime.env_file;

        let storage_writable = fs::create_dir_all(&runtime.storage).is_ok() && {
            let probe = runtime.storage.join(".write-test");
            let written = fs::write(&probe, b"ok").is_ok();
            let _ = fs::remove_file(&probe);
            written
        };
        let key = laravel::config().app.key.as_deref().is_some_and(|key| !key.is_empty());

        vec![
            Check::new("The environment file can be written", env_file.is_writable()).detail(shown(env_file.path())),
            Check::new("The storage directory can be written", storage_writable).detail(shown(&runtime.storage)),
            Check::new("An encryption key is set", key).detail(if runtime.generated_key {
                context.translate("Generated for you and saved as APP_KEY.")
            } else {
                "APP_KEY".to_owned()
            }),
        ]
    }
}

#[async_trait::async_trait]
impl Step for Requirements {
    fn key(&self) -> &'static str {
        "requirements"
    }

    fn title(&self) -> &'static str {
        "Requirements"
    }

    fn description(&self) -> &'static str {
        "A quick look at the server before anything is written."
    }

    async fn checks(&self, context: &Context) -> laravel::Result<Vec<Check>> {
        Ok(Self::checks_for(context).await)
    }

    async fn is_complete(&self, context: &Context) -> laravel::Result<bool> {
        Ok(Self::checks_for(context)
            .await
            .iter()
            .all(|check| check.state == CheckState::Passed))
    }

    async fn run(&self, context: &Context, _input: &Input) -> Result<(), Rejection> {
        if Self::checks_for(context)
            .await
            .iter()
            .all(|check| check.state == CheckState::Passed)
        {
            Ok(())
        } else {
            Err(Rejection::message("Fix the failing requirements, then check again."))
        }
    }
}

/// A path as the visitor reads it: relative paths without the leading `./`, with forward slashes
/// on every system.
fn shown(path: &std::path::Path) -> String {
    path.strip_prefix(".")
        .unwrap_or(path)
        .display()
        .to_string()
        .replace('\\', "/")
}

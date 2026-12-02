use std::collections::BTreeSet;

use laravel::config::database::ConnectionConfig;
use laravel::prelude::*;
use laravel::process::Process;

use super::database::current;
use crate::{Check, Context, Inner, Input, Rejection, Step};

pub(crate) struct Migrations;

/// The migrations that haven't run yet, in order.
async fn pending(context: &Context) -> laravel::Result<Vec<&'static str>> {
    let Some((_, connection)) = current(&context.installer.inner) else {
        return Ok(context.migrations.clone());
    };

    let ran: BTreeSet<String> = ran(&connection).await;

    let mut pending: Vec<_> = context
        .migrations
        .iter()
        .copied()
        .filter(|name| !ran.contains(*name))
        .collect();
    pending.sort_unstable();

    Ok(pending)
}

/// The names in the `migrations` table, which doesn't exist before the first migration.
async fn ran(connection: &ConnectionConfig) -> BTreeSet<String> {
    let mut probe = connection.clone();
    probe.acquire_timeout = std::time::Duration::from_secs(5).into();
    probe.max_connections = 1;

    let Ok(connection) = laravel::db::manager().connect(probe) else {
        return BTreeSet::new();
    };
    let Ok(rows) = connection.query("SELECT migration FROM migrations").select().await else {
        return BTreeSet::new();
    };

    rows.iter()
        .filter_map(|row| row.try_get::<String>("migration").ok())
        .collect()
}

/// Runs `<this binary> migrate --force`, pointed at the database setup chose. The variables are
/// passed explicitly because this process loaded the old `.env` into its environment at startup.
async fn run_binary(inner: &Inner, variables: Vec<(String, String)>) -> Result<(), String> {
    let binary = std::env::current_exe().map_err(|error| error.to_string())?;
    let binary = binary.to_string_lossy().into_owned();

    let result = Process::new([binary.as_str(), "migrate", "--force"])
        .path(&inner.runtime().base_path)
        .envs(variables)
        .timeout(10.minutes())
        .run()
        .await
        .map_err(|error| error.to_string())?;

    if result.successful() {
        Ok(())
    } else {
        let output = format!("{}\n{}", result.output(), result.error_output());
        let tail: Vec<&str> = output.trim().lines().rev().take(12).collect();
        Err(tail.into_iter().rev().collect::<Vec<_>>().join("\n"))
    }
}

#[async_trait::async_trait]
impl Step for Migrations {
    fn key(&self) -> &'static str {
        "migrations"
    }

    fn title(&self) -> &'static str {
        "Tables"
    }

    fn description(&self) -> &'static str {
        "Creates the application's tables in the database."
    }

    fn action(&self) -> &'static str {
        "Create the tables"
    }

    fn done(&self) -> &'static str {
        "Tables created"
    }

    async fn checks(&self, context: &Context) -> laravel::Result<Vec<Check>> {
        let pending = pending(context).await?;
        let total = context.migrations.len();

        Ok(vec![if pending.is_empty() {
            Check::new(context.translate("Every table is in place"), true)
        } else {
            let label = context
                .translate(":count of :total migrations still to run")
                .replace(":count", &pending.len().to_string())
                .replace(":total", &total.to_string());
            Check::pending(label).detail(pending.join("\n"))
        }])
    }

    async fn is_complete(&self, context: &Context) -> laravel::Result<bool> {
        Ok(pending(context).await?.is_empty())
    }

    async fn run(&self, context: &Context, _input: &Input) -> Result<(), Rejection> {
        let inner = &context.installer.inner;
        let mut variables = Vec::new();
        if let Some((name, connection)) = current(inner) {
            variables.push(("DB_CONNECTION".to_owned(), name));
            if let laravel::config::database::Source::Url(url) = &connection.source {
                variables.push(("DATABASE_URL".to_owned(), url.clone()));
            }
        }

        let outcome = match &inner.runner {
            Some(runner) => runner(variables).await,
            None => run_binary(inner, variables).await,
        };

        outcome.map_err(|output| Rejection::message("The migrations failed.").detail(output))
    }
}

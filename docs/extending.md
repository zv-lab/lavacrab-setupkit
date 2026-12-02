# Extending the wizard

Besides adding steps with `step`, the builder can place steps among the built-in ones, reword any step, and add requirements:

```rust
use lavacrab_setupkit::{Labels, RequireHttps};

SetupKit::new("Acme")
    .database([Driver::Postgres])
    .step(CreateAccount)
    .step_before("database", License)          // or step_after("migrations", …)
    .relabel(
        "database",
        Labels::new()
            .title("Storage")
            .description("Acme keeps everything in PostgreSQL.")
            .action("Connect")
            .done("Storage connected"),
    )
    .requirement(DiskSpace)                    // checked on the requirements step
    .extend(RequireHttps)
```

The built-in steps are keyed `requirements`, `database` and `migrations`. A step placed beside a key that doesn't exist, or two steps with one key, stop the application at startup with a message saying which.

**Requirements** implement `Requirement`, returning a `Check` that passes or fails; the requirements step lists them under the built-in checks and won't go on until all pass. `Context` tells them about the visit: `is_secure()`, `host()` and `is_local()`.

**`RequireHttps`** is one, included: passwords typed into the database and account steps must not cross the network in the clear, so the wizard waits until it is opened over HTTPS. Setting up through `localhost` is allowed as is. Behind a load balancer that ends TLS, trust it as a proxy so the application sees the original scheme.

**Extensions** bundle these changes so they can be shared between applications or crates. An extension is any type with `Extension::extend`, which receives the builder and returns it:

```rust
use lavacrab_setupkit::{Extension, SetupKit};

struct DemoData;

impl Extension for DemoData {
    fn extend(self, kit: SetupKit) -> SetupKit {
        kit.step_after("account", ImportDemo)
    }
}
```

**Optional steps.** `Field::checkbox("demo", "Add the demo projects").checked(true)` draws a box to tick, and `input.checked("demo")` reads it. A step counts as complete when `is_complete` says so; for a choice that leaves nothing in the database, such as declining demo data, call `context.remember("demo")` in `run` and check `context.remembers("demo")` in `is_complete`. The choice is kept in the installer's storage directory.

**Arriving signed in.** The finish page's button opens `home`. To have it open the application already signed in as the account the wizard just made, give a `Handoff` that returns a one-time link, and a route of your own that redeems it:

```rust
use lavacrab_setupkit::{Context, Handoff, async_trait};

struct SignIn;

#[async_trait]
impl Handoff for SignIn {
    async fn url(&self, _context: &Context) -> laravel::Result<String> {
        let ticket = laravel::str::random(48);
        laravel::cache::put(&format!("setup-sign-in:{ticket}"), first_user_id().await?, 10.minutes()).await?;
        Ok(format!("/setup/sign-in/{ticket}"))
    }
}

SetupKit::new("Acme").handoff(SignIn)
```

Only the browser holding the setup token sees the finish page, but keep the link short-lived and pull it from the cache when it's used. When the handoff fails, the button falls back to `home`.

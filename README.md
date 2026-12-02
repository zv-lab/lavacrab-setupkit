# LavaCrab SetupKit

[![CI](https://github.com/zv-lab/lavacrab-setupkit/actions/workflows/ci.yml/badge.svg)](https://github.com/zv-lab/lavacrab-setupkit/actions/workflows/ci.yml)
[![Laravel for Rust](https://img.shields.io/badge/laravel%2Frust--framework-0.1-FF2D20?logo=laravel&logoColor=white)](https://github.com/laravel/rust-framework)

A web installer for [Laravel for Rust](https://github.com/laravel/rust-framework) applications, in the spirit of WordPress's.

On a fresh copy of your application, every page leads to `/install`, where the person setting it up:

1. enters the **setup token** the server printed to its log,
2. passes the **requirements** checks: writable `.env` and storage, and an `APP_KEY` (generated if missing),
3. enters **database** credentials, which are tested and written to `.env` without a restart,
4. runs the **migrations**,
5. completes your application's **own steps**, such as creating the first account.

Then `/install` closes for good. The wizard is server-rendered with MiniJinja and needs no frontend build or database to start. It ships in English and Indonesian.

## Installation

```toml
[dependencies]
lavacrab-setupkit = { version = "0.1", features = ["postgres"] }
```

Enable the features for the databases the wizard may offer: `postgres`, `mysql` or `sqlite`. They turn on the matching `laravel-rust` database drivers.

Register SetupKit as a service provider:

```rust
use lavacrab_setupkit::{Driver, SetupKit, Theme};

Application::configure().with_providers(|providers| {
    providers.add(
        SetupKit::new("Acme")
            .logo(include_str!("../resources/logo.svg"))
            .theme(Theme::new().accent("#2f5ff0"))
            .database([Driver::Postgres])
            .step(CreateAccount)
            .translations("id", include_str!("../lang/id.json"))
            .version(env!("CARGO_PKG_VERSION"))
            .footer("© :year Acme Inc.")
            .footer_link("Documentation", "https://docs.acme.test")
            .home("/login"),
    );
})
```

Start the server and open the address it logs with the setup token. `./your-app setupkit:token` prints it again.

## Steps

A step decides for itself whether it's complete, so the wizard resumes at the first open step, and an application set up by hand only asks for what's missing. Visitors can go back to a finished step and run it again, so `fields` should show the saved values and `run` should update what an earlier run made rather than make it twice.

```rust
use lavacrab_setupkit::{Context, Field, Input, Rejection, Step, Width, async_trait};

pub struct CreateAccount;

#[async_trait]
impl Step for CreateAccount {
    fn key(&self) -> &'static str { "account" }
    fn title(&self) -> &'static str { "Your account" }
    fn description(&self) -> &'static str { "You'll sign in with this account." }
    fn action(&self) -> &'static str { "Create account" }

    async fn fields(&self, _context: &Context) -> laravel::Result<Vec<Field>> {
        Ok(vec![
            Field::email("email", "Email"),
            Field::password("password", "Password").width(Width::Half),
            Field::password("password_confirmation", "Confirm password").width(Width::Half),
        ])
    }

    async fn is_complete(&self, _context: &Context) -> laravel::Result<bool> {
        Ok(User::query().exists().await?)
    }

    async fn run(&self, _context: &Context, input: &Input) -> Result<(), Rejection> {
        let email = input.required("email")?;
        // Create the user...
        Ok(())
    }
}
```

- **Fields** come ready-made and styled; see [Fields](docs/fields.md). `Width::Wide`, `Half` and `Narrow` let short fields share a row.
- **Checks** show facts above the form: passed, failed, or `Check::pending` for work the step itself will do.
- **Rejections** point at a field or the whole step, with `:placeholders` filled from `Rejection::with` and an optional technical detail.

Write titles, labels and messages in English. `translations` takes a `{"English": "Translation"}` JSON catalog per language; add languages to the menu with `locales` and their flags with `flag("fr", "/images/flags/fr.svg")`.

## Documentation

- [Fields](docs/fields.md): every field type, and how to restyle or replace them
- [Extending the wizard](docs/extending.md): placing and relabelling steps, requirements, extensions, optional steps, signing in at the end
- [Theming](docs/theming.md): the theme builder, design tokens, your own templates, toasts and the footer

## Configuration

| Variable | Default | |
| --- | --- | --- |
| `SETUPKIT_ENABLED` | `true`, or `false` in the `testing` environment | Turns the wizard on or off |
| `SETUPKIT_STORAGE` | `storage/setupkit` | Where the token and the installed marker live |
| `SETUPKIT_ENV_FILE` | `.env` | The environment file the wizard edits |

## Security

- The wizard runs outside the `web` middleware group, because sessions may live in a database that isn't there yet. The setup token, a `SameSite=Strict` cookie and a same-origin check protect its forms instead.
- The token is compared in constant time. On Unix, it's written owner-only with a `.gitignore` beside it.
- Passwords are never sent back to the browser.

## Good to know

- When `DATABASE_URL` comes from the server's environment rather than `.env`, the database step only checks that the database answers.
- If SetupKit creates `.env` from `.env.example` at startup, restart the server once so settings such as its port and `APP_URL` apply.
- Queue workers and other processes that started before setup keep their old database settings until they restart.

## Testing

```sh
cargo test
```

## Third-party code

`public/ding.js` is [Ding](https://github.com/YusufCeng1z/ding) 0.0.9 by Yusuf Cengiz, vendored unmodified under the MIT license, which its header carries.

## License

LavaCrab SetupKit is open-source software licensed under the [MIT license](LICENSE.md).

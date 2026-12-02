# LavaCrab SetupKit

A WordPress-style setup wizard for [Laravel for Rust](https://github.com/laravel/rust-framework) applications.

On a fresh copy of your application, every page leads to `/install`. There, the person setting it up:

1. verifies the **setup token** the server printed to its log, so nobody else can take over a fresh install,
2. passes the **requirements** checks: a writable `.env` and storage, and an `APP_KEY`, generated when missing,
3. enters **database** credentials, which are tested, written to `.env` and used right away without a restart,
4. creates the **tables** by running the application's migrations,
5. completes the application's **own steps**, such as naming the site or creating the first account.

When every step is complete, SetupKit writes `storage/setupkit/installed.json`, forgets the token, and closes `/install` for good.

The wizard is server-rendered with MiniJinja and ships its own stylesheet and a few lines of optional JavaScript, so it works before any frontend build or database exists. It speaks English and Indonesian.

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

Start the server and open the address it logs together with the setup token. `./your-app setupkit:token` prints the token again.

## Steps

A step looks at the world to decide whether it's complete, so the wizard always resumes at the first open step, and an application that was set up by hand only asks for what's missing.

Visitors can go back: each step links to the one before, and the path in the rail links to every step up to the open one. A finished step opens with its fields filled from what it saved, a **Save changes** button that runs it again, and **Keep it as it is** to move on. Show the saved values in `fields`, and let `run` change what an earlier run made rather than make it twice.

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

- **Fields** come ready-made and styled; see [Fields](#fields). `Width::Wide`, `Half` and `Narrow` let short fields share a row.
- **Checks** show facts above the form: passed, failed, or `Check::pending` for work the step itself will do.
- **Rejections** point at a field or the whole step, with `:placeholders` filled from `Rejection::with` and an optional technical detail.

Titles, labels, help and messages are English. SetupKit translates them with the catalogs given to `translations`, a `{"English": "Translation"}` JSON object per language. Add languages with `locales`; the language menu shows each with its flag and lets the visitor search them. English and Indonesian come with flags, `flag("fr", "/images/flags/fr.svg")` adds one, and a language without a flag shows its code.

## Fields

Every field is a component with its label, help and error drawn the same way:

| Builder | Draws |
| --- | --- |
| `Field::text`, `email`, `password`, `number`, `url` | A one-line input; passwords get a Show button |
| `Field::textarea` | Several lines, `.rows(6)` tall |
| `Field::select(name, label, options)` | A styled drop-down; `.placeholder("Choose one")` adds an empty first choice |
| `Field::radio(name, label, options)` | Options shown side by side, each with an optional `.hint(value, "…")` |
| `Field::checkbox` | One box to tick, read with `input.checked(name)` |
| `Field::custom(name, label, "install.color")` | Your own view inside the shared label, help and error |

Each field also takes `.value`, `.help`, `.placeholder`, `.optional`, `.autocomplete`, `.width`, `.class("is-accent")` for the wrapper, and `.attribute("maxlength", "60")` for the control, for anything else HTML allows, such as `pattern`, `min` or `data-*` (event handlers are refused).

```rust
Field::radio("plan", "Plan", [("free", "Free"), ("pro", "Pro")])
    .value("free")
    .hint("pro", "Everything, for teams."),
Field::textarea("about", "About your team").rows(5).attribute("maxlength", "500").optional(),
```

To restyle them, change the field tokens on `.sk` from a stylesheet added with `Theme::stylesheet`:

```css
.sk {
    --sk-field-height: 2.5rem;
    --sk-field-padding: 0.75rem;
    --sk-field-bg: #fafafa;
    --sk-field-radius: 6px;
    --sk-field-ring: rgb(124 58 237 / 0.2);
    --sk-choice-bg-checked: #f5f3ff;
    --sk-choice-mark-size: 16px;
}
```

Every wrapper carries `sk-field is-<kind>` and `data-kind`, so `.sk-field.is-radio .sk-choices { grid-template-columns: 1fr; }` stacks one group's options, for example. To change a component's markup, copy its view from [`resources/views/fields`](resources/views/fields) to `resources/views/vendor/setupkit/fields/`. A custom field's view receives `field` and `id`, and can `{% include "setupkit::fields.attributes" %}` to carry the name, state and attributes every control has.

## Extending the wizard

Every application needs something a little different. Besides adding steps with `step`, the builder can place steps among the built-in ones, reword any step, and add requirements:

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

## Toasts

Each step reports how it went in a toast, drawn with [Ding](https://github.com/YusufCeng1z/ding). While a form is sent, a loading toast appears at once; the next page replaces the current one in place, and the same toast morphs into "Connected to the database", "Tables created" or what went wrong. Without JavaScript, forms post the ordinary way and the pages still say everything the toasts do.

A step names its toast with `done`, which defaults to ":step saved":

```rust
fn done(&self) -> &'static str {
    "Your account is ready"
}
```

`Theme::toasts` places them (`Toasts::TopCenter` by default, or any corner) or turns them off with `Toasts::Off`. Toasts take the wizard's colors and font from the `--sk-*` tokens; Ding's own `--tst-*` properties are there for anything more.

## Footer

The foot of every page carries your application's own lines on the left and SetupKit's credit on the right. `version` shows your version beside the application's name, `footer` adds a line such as a copyright notice, and `footer_link` adds a link such as your documentation or support. Write them in English: they are translated with your `translations` like everything else, and `:year` becomes the current year. Links open in a new tab unless they are a path on your own site.

## Theming

The wizard should look like part of your application. There are three levels, from a few lines to full control.

**1. The theme builder** covers what most applications change:

```rust
use lavacrab_setupkit::{Rail, Scheme, Theme};

SetupKit::new("Acme").theme(
    Theme::new()
        .accent("#7c3aed")              // buttons, links and the rail
        .accent_contrast("#ffffff")     // text on the accent; use a dark one for a light accent
        .font("Inter, system-ui, sans-serif")
        .mono_font("'JetBrains Mono', monospace")
        .radius(8)                      // fields and buttons; panels and the frame scale with it
        .scheme(Scheme::Auto)           // Light (default), Dark, or Auto from the visitor's system
        .rail(Rail::Surface)            // Accent (default) fills the rail; Surface keeps it quiet
        .stylesheet("/css/setup.css"),  // loaded after the wizard's own stylesheet
)
```

**2. Design tokens and classes.** Every color, font, radius and width is a `--sk-*` custom property on `.sk`, the page's `<body>`, and every element has an `sk-` class. A stylesheet from `Theme::stylesheet`, served from your `public` directory, can change any of them:

```css
.sk {
    --sk-paper: #f4f4f5;          /* page background */
    --sk-surface: #ffffff;        /* the frame */
    --sk-sunken: #f4f4f5;         /* quiet backgrounds */
    --sk-ink: #09090b;            /* text */
    --sk-muted: #71717a;          /* secondary text */
    --sk-line: #e4e4e7;           /* dividers */
    --sk-frame-width: 60rem;
    --sk-content-width: 40rem;
}

.sk-button {
    letter-spacing: 0.01em;
}
```

Colors are written with `light-dark()`, so one value can serve both schemes: `--sk-paper: light-dark(#f4f4f5, #09090b)`. The body also carries `data-scheme`, `data-rail` and `data-page` (`welcome`, `step-<key>` or `done`) for rules that only apply to one of them. The full list of tokens is at the top of [`public/setupkit.css`](public/setupkit.css).

**3. Your own templates.** Copy any view from [`resources/views`](resources/views) into your application at `resources/views/vendor/setupkit/` and change it; the copy wins over the one SetupKit embeds. The layout is split so you rarely need to copy much:

| View | What it draws |
| --- | --- |
| `layout.html` | The page: head, frame, rail, stage and credit |
| `partials/head.html` | Empty; add web fonts, icons or meta tags to every page |
| `partials/rail.html` | Your name and logo, the path through setup, the note at the bottom |
| `partials/language-menu.html` | The language menu |
| `partials/check.html` | One requirement or pending migration |
| `partials/field.html` | One form field with its label, help and error |
| `fields/input.html`, `textarea.html`, `select.html`, `radio.html`, `checkbox.html` | Each kind of control |
| `partials/footer.html` | The foot of the page: your version, lines and links, then the credit |
| `partials/credit.html` | The "Powered by" line |
| `welcome.html`, `step.html`, `done.html` | The setup token page, every step, the last page |

To replace the whole stylesheet instead, put your own at `public/vendor/setupkit/setupkit.css`. Keep the `data-*` attributes the templates use: the script that formats the token, searches languages and reveals passwords looks for them.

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

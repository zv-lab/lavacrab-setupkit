use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use lavacrab_setupkit::{
    Context, Extension, Field, Handoff, Input, Labels, Rail, Rejection, RequireHttps, Scheme, SetupKit, Step, Theme,
    Toasts, async_trait,
};

/// A step that stores a greeting in `.env`, so each test's progress stays in its own file.
struct Greeting;

#[async_trait]
impl Step for Greeting {
    fn key(&self) -> &'static str {
        "greeting"
    }

    fn title(&self) -> &'static str {
        "Greeting"
    }

    fn description(&self) -> &'static str {
        "What the application says first."
    }

    async fn fields(&self, _context: &Context) -> laravel::Result<Vec<Field>> {
        Ok(vec![Field::text("greeting", "Greeting")])
    }

    async fn is_complete(&self, context: &Context) -> laravel::Result<bool> {
        Ok(context.env_file().get("GREETING").is_some())
    }

    async fn run(&self, context: &Context, input: &Input) -> Result<(), Rejection> {
        let greeting = input.required("greeting")?;
        if greeting.len() > 20 {
            return Err(Rejection::field("greeting", "Keep it under :max characters.").with("max", 20));
        }
        context
            .env_file()
            .set(&[("GREETING", greeting)])
            .map_err(|error| Rejection::message("The environment file can't be written.").detail(error.to_string()))
    }
}

/// An optional step: ticking the box stores demo data, leaving it records the choice instead.
struct DemoData;

#[async_trait]
impl Step for DemoData {
    fn key(&self) -> &'static str {
        "demo"
    }

    fn title(&self) -> &'static str {
        "Demo data"
    }

    fn description(&self) -> &'static str {
        "Start with examples to look around."
    }

    async fn fields(&self, _context: &Context) -> laravel::Result<Vec<Field>> {
        Ok(vec![
            Field::checkbox("demo", "Add demo data").help("Three sample greetings."),
        ])
    }

    async fn is_complete(&self, context: &Context) -> laravel::Result<bool> {
        Ok(context.env_file().get("DEMO").is_some() || context.remembers("demo"))
    }

    async fn run(&self, context: &Context, input: &Input) -> Result<(), Rejection> {
        let saved = if input.checked("demo") {
            context.env_file().set(&[("DEMO", "1")])
        } else {
            context.remember("demo")
        };
        saved.map_err(|error| Rejection::message("Something went wrong.").detail(error.to_string()))
    }
}

/// Bundles the demo step with new wording for the requirements step.
struct Demo;

impl Extension for Demo {
    fn extend(self, kit: SetupKit) -> SetupKit {
        kit.step_before("greeting", DemoData).relabel(
            "requirements",
            Labels::new()
                .title("Server check")
                .description("Making sure the server is ready."),
        )
    }
}

/// Every kind of field, to see how each is drawn.
struct Profile;

#[async_trait]
impl Step for Profile {
    fn key(&self) -> &'static str {
        "profile"
    }

    fn title(&self) -> &'static str {
        "Profile"
    }

    fn description(&self) -> &'static str {
        "About the team."
    }

    async fn fields(&self, _context: &Context) -> laravel::Result<Vec<Field>> {
        Ok(vec![
            Field::url("website", "Website").placeholder("https://acme.test"),
            Field::textarea("about", "About").rows(6).attribute("maxlength", "500"),
            Field::select("size", "Team size", [("small", "Small"), ("large", "Large")]).placeholder("Choose one"),
            Field::radio("plan", "Plan", [("free", "Free"), ("pro", "Pro")])
                .value("pro")
                .hint("pro", "Everything, for teams."),
            Field::custom("motto", "Motto", "setupkit::fields.textarea").class("is-motto"),
        ])
    }

    async fn is_complete(&self, _context: &Context) -> laravel::Result<bool> {
        Ok(false)
    }

    async fn run(&self, _context: &Context, _input: &Input) -> Result<(), Rejection> {
        Err(Rejection::field("plan", "Pick a plan."))
    }
}

fn configure() -> ApplicationBuilder {
    configure_with(SetupKit::new("Acme").step(Greeting).home("/home"))
}

/// A test application with `kit`, keeping the wizard's files in a directory of their own.
fn configure_with(kit: SetupKit) -> ApplicationBuilder {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let directory = std::env::temp_dir().join(format!(
        "setupkit-wizard-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(".env"), "APP_NAME=Acme\n").unwrap();

    let storage = directory.join("setupkit").to_string_lossy().into_owned();
    let env_file = directory.join(".env").to_string_lossy().into_owned();

    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(move |providers| {
            providers.add(kit);
        })
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.get("/home", async || "Home");
            });
        })
        .with_envs([
            ("SETUPKIT_ENABLED", "true"),
            ("SETUPKIT_STORAGE", storage.as_str()),
            ("SETUPKIT_ENV_FILE", env_file.as_str()),
        ])
}

fn create() -> Application {
    configure().create()
}

async fn token() -> laravel::Result<String> {
    Ok(laravel::resolve::<SetupKit>().await?.setup_token()?)
}

#[laravel::test(app = create)]
async fn every_page_leads_to_the_setup_token_first(app: Application) {
    app.get("/home").await.assert_redirect_to("/install");
    app.get("/install")
        .await
        .assert_ok()
        .assert_see("Set up Acme")
        .assert_see("Step 1 of 3")
        .assert_see("Verify token")
        .assert_see("Powered by")
        .assert_see("LavaCrab SetupKit");
    app.get("/vendor/setupkit/setupkit.css").await.assert_ok();
    app.get("/vendor/setupkit/setupkit.js").await.assert_ok();
}

#[laravel::test(app = create)]
async fn the_token_is_verified_before_any_step_opens(app: Application) -> laravel::Result<()> {
    app.post("/install")
        .form([("token", "")])
        .await
        .assert_unprocessable()
        .assert_see("Enter the setup token.");

    app.post("/install")
        .form([("token", "AAAAA-BBBBB-CCCCC-DDDDD")])
        .await
        .assert_unprocessable()
        .assert_see("That setup token doesn't match.")
        .assert_see("AAAAA-BBBBB-CCCCC-DDDDD");

    app.get("/install/greeting").await.assert_redirect_to("/install");

    let token = token().await?;
    let verified = app
        .post("/install")
        .form([("token", token.to_lowercase().as_str())])
        .await;
    verified.assert_redirect_to("/install");

    app.get("/install")
        .with_cookies_from(&verified)
        .await
        .assert_ok()
        .assert_see("Setup token verified")
        .assert_see("Continue to Greeting")
        .assert_dont_see("Verify token");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_language_follows_the_visitor_from_page_to_page(app: Application) {
    let switched = app
        .get("/install/language/ID")
        .header("referer", "http://localhost/install")
        .await;
    switched.assert_redirect_to("/install");

    app.get("/install")
        .with_cookies_from(&switched)
        .await
        .assert_see("Instal Acme")
        .assert_see("Verifikasi token");

    app.get("/install/language/id")
        .header("referer", "https://elsewhere.test/phish")
        .await
        .assert_redirect_to("/install");
}

#[laravel::test(app = create)]
async fn steps_run_in_order_and_setup_then_closes_for_good(app: Application) -> laravel::Result<()> {
    let token = token().await?;

    app.get("/install/greeting")
        .cookie("setupkit_token", &token)
        .await
        .assert_ok()
        .assert_see("Step 3 of 3");

    app.post("/install/greeting")
        .cookie("setupkit_token", &token)
        .form([("greeting", "This greeting is far too long")])
        .await
        .assert_unprocessable()
        .assert_see("Keep it under 20 characters.");

    app.get("/install/finish")
        .cookie("setupkit_token", &token)
        .await
        .assert_redirect_to("/install/greeting");

    app.post("/install/greeting")
        .cookie("setupkit_token", &token)
        .form([("greeting", "Hello")])
        .await
        .assert_redirect_to("/install/finish");

    app.get("/install/finish")
        .cookie("setupkit_token", &token)
        .await
        .assert_ok()
        .assert_see("Acme is ready");

    app.get("/install").await.assert_redirect_to("/home");
    app.get("/home").await.assert_ok().assert_see("Home");

    Ok(())
}

#[laravel::test]
async fn the_wizard_stays_off_in_tests_unless_enabled() {
    let app = configure().with_envs([("SETUPKIT_ENABLED", "false")]).create();

    app.get("/install").await.assert_not_found();
    app.get("/home").await.assert_ok();
}

#[laravel::test]
async fn the_language_menu_shows_a_flag_or_the_code_of_each_language() {
    let app = configure_with(
        SetupKit::new("Acme")
            .locales([
                ("en", "English"),
                ("id", "Bahasa Indonesia"),
                ("fr", "Français"),
                ("ja", "日本語"),
            ])
            .flag("ja", "/images/flags/jp.svg")
            .step(Greeting),
    )
    .create();

    app.get("/install")
        .await
        .assert_see_html(r#"<img class="sk-flag" src="/vendor/setupkit/flags/gb.svg""#)
        .assert_see_html(r#"<img class="sk-flag" src="/vendor/setupkit/flags/id.svg""#)
        .assert_see_html(r#"<span class="sk-flag is-code">FR</span>"#)
        .assert_see_html(r#"<img class="sk-flag" src="/images/flags/jp.svg""#)
        .assert_see_html(r#"data-language="français fr""#)
        .assert_see("Search languages");

    app.get("/vendor/setupkit/flags/gb.svg").await.assert_ok();
}

#[laravel::test]
async fn the_theme_styles_every_page() {
    let app = configure_with(
        SetupKit::new("Acme")
            .theme(
                Theme::new()
                    .accent("#7c3aed")
                    .font("Inter, sans-serif")
                    .scheme(Scheme::Auto)
                    .rail(Rail::Surface)
                    .stylesheet("/css/setup.css"),
            )
            .step(Greeting),
    )
    .create();

    app.get("/install")
        .await
        .assert_see_html("<style>.sk { --sk-accent: #7c3aed; --sk-font: Inter, sans-serif; }</style>")
        .assert_see_html(r#"<link rel="stylesheet" href="/css/setup.css">"#)
        .assert_see_html(r#"<body class="sk" data-scheme="auto" data-rail="surface" data-page="welcome">"#);
}

#[laravel::test]
async fn the_application_adds_its_own_lines_to_the_footer() {
    let app = configure_with(
        SetupKit::new("Acme")
            .version("2.4.0")
            .footer("© :year Acme Inc.")
            .footer_link("Documentation", "https://docs.acme.test")
            .footer_link("Help", "/help")
            .step(Greeting),
    )
    .create();

    app.get("/install")
        .await
        .assert_see_html(r#"Acme <span class="sk-footer-version">2.4.0</span>"#)
        .assert_see("Acme Inc.")
        .assert_dont_see(":year")
        .assert_see_html(r#"<a href="https://docs.acme.test" target="_blank" rel="noopener">Documentation</a>"#)
        .assert_see_html(r#"<a href="/help">Help</a>"#)
        .assert_see("Powered by");
}

#[test]
#[should_panic(expected = "footer link")]
fn a_footer_link_must_be_a_web_address_or_a_path() {
    let _ = SetupKit::new("Acme").footer_link("Click", "javascript:alert(1)");
}

#[laravel::test(app = create)]
async fn toasts_report_how_each_step_went(app: Application) -> laravel::Result<()> {
    let token = token().await?;

    let verified = app.post("/install").form([("token", token.as_str())]).await;
    verified.assert_redirect_to("/install");
    app.get("/install")
        .with_cookies_from(&verified)
        .await
        .assert_see_html(r#""show":{"type":"success","title":"Setup token verified"}"#);

    app.post("/install")
        .form([("token", "AAAAA-BBBBB-CCCCC-DDDDD")])
        .await
        .assert_see_html(r#""show":{"type":"error","title":"Check the highlighted fields."}"#);

    app.post("/install/greeting")
        .cookie("setupkit_token", &token)
        .form([("greeting", "This greeting is far too long")])
        .await
        .assert_see_html(r#""show":{"type":"error","title":"Check the highlighted fields."}"#);

    app.post("/install/greeting")
        .cookie("setupkit_token", &token)
        .form([("greeting", "Hello")])
        .await
        .assert_redirect_to("/install/finish");

    app.get("/install/finish")
        .cookie("setupkit_token", &token)
        .cookie("setupkit_notice", "greeting")
        .await
        .assert_see_html(r#""show":{"type":"success","title":"Greeting saved"}"#);

    Ok(())
}

#[laravel::test]
async fn toasts_can_be_turned_off() {
    let app = configure_with(
        SetupKit::new("Acme")
            .theme(Theme::new().toasts(Toasts::Off))
            .step(Greeting),
    )
    .create();

    app.get("/install")
        .await
        .assert_ok()
        .assert_dont_see_html(r#"id="sk-toasts""#);
}

fn create_with_profile() -> Application {
    configure_with(SetupKit::new("Acme").step(Profile)).create()
}

fn create_extended() -> Application {
    configure_with(SetupKit::new("Acme").step(Greeting).extend(Demo)).create()
}

fn create_with_https() -> Application {
    configure_with(SetupKit::new("Acme").step(Greeting).extend(RequireHttps)).create()
}

#[laravel::test(app = create_extended)]
async fn extensions_place_steps_among_the_others_and_reword_them(app: Application) -> laravel::Result<()> {
    let token = token().await?;

    app.get("/install/requirements")
        .cookie("setupkit_token", &token)
        .await
        .assert_ok()
        .assert_see("Server check")
        .assert_see("Making sure the server is ready.")
        .assert_dont_see("Requirements")
        .assert_see_in_order(&["Server check", "Demo data", "Greeting"]);

    app.get("/install/demo")
        .cookie("setupkit_token", &token)
        .await
        .assert_ok()
        .assert_see("Step 3 of 4")
        .assert_see_html(r#"type="checkbox" id="field-demo" name="demo" value="1""#)
        .assert_see("Three sample greetings.");

    app.get("/install/greeting")
        .cookie("setupkit_token", &token)
        .await
        .assert_redirect_to("/install/demo");

    Ok(())
}

#[laravel::test(app = create_extended)]
async fn a_step_remembers_a_choice_that_leaves_nothing_behind(app: Application) -> laravel::Result<()> {
    let token = token().await?;

    app.post("/install/demo")
        .cookie("setupkit_token", &token)
        .form([("demo", "")])
        .await
        .assert_redirect_to("/install/greeting");

    app.get("/install/demo")
        .cookie("setupkit_token", &token)
        .await
        .assert_ok()
        .assert_see("Keep it as it is");

    Ok(())
}

#[test]
#[should_panic(expected = "beside `database`")]
fn a_step_cannot_be_placed_beside_a_missing_one() {
    let _ = configure_with(SetupKit::new("Acme").step_after("database", Greeting)).create();
}

#[laravel::test(app = create_with_https)]
async fn https_can_be_required_except_on_this_computer(app: Application) -> laravel::Result<()> {
    let token = token().await?;

    app.get("/install/requirements")
        .cookie("setupkit_token", &token)
        .header("host", "acme.example")
        .await
        .assert_ok()
        .assert_see("The wizard is served over HTTPS")
        .assert_see("Open https://acme.example/install instead");

    app.post("/install/requirements")
        .cookie("setupkit_token", &token)
        .header("host", "acme.example")
        .header("origin", "http://acme.example")
        .await
        .assert_unprocessable()
        .assert_see("Fix the failing requirements, then check again.");

    app.get("/install/greeting")
        .cookie("setupkit_token", &token)
        .header("host", "acme.example")
        .await
        .assert_redirect_to("/install/requirements");

    app.get("/install/requirements")
        .cookie("setupkit_token", &token)
        .header("host", "localhost:8000")
        .await
        .assert_ok()
        .assert_see("Not needed while setting up on this computer.");

    Ok(())
}

#[laravel::test(app = create_with_profile)]
async fn every_kind_of_field_has_a_component(app: Application) -> laravel::Result<()> {
    let token = token().await?;

    app.get("/install/profile")
        .cookie("setupkit_token", &token)
        .await
        .assert_ok()
        .assert_see_html(r#"type="url" value="" placeholder="https://acme.test""#)
        .assert_see_html(r#"<textarea class="sk-control sk-textarea" rows="6""#)
        .assert_see_html(r#"maxlength="500""#)
        .assert_see_html(r#"<option value="" disabled selected>Choose one</option>"#)
        .assert_see_html(r#"<svg class="sk-select-icon""#)
        .assert_see_html(r#"<legend class="sk-label">"#)
        .assert_see_html(r#"type="radio" name="plan" value="pro" checked"#)
        .assert_see("Everything, for teams.")
        .assert_see_html(r#"is-custom is-motto""#);

    app.post("/install/profile")
        .cookie("setupkit_token", &token)
        .form([("plan", "free")])
        .await
        .assert_unprocessable()
        .assert_see("Pick a plan.")
        .assert_see_html(r#"type="radio" name="plan" value="free" checked"#);

    Ok(())
}

#[test]
#[should_panic(expected = "without event handlers")]
fn a_field_refuses_event_handler_attributes() {
    let _ = Field::text("name", "Name").attribute("onfocus", "alert(1)");
}

#[laravel::test(app = create)]
async fn going_back_reopens_a_finished_step_to_change_it(app: Application) -> laravel::Result<()> {
    let token = token().await?;

    app.get("/install/greeting")
        .cookie("setupkit_token", &token)
        .await
        .assert_see("Back to Requirements")
        .assert_see_html(r#"<a class="sk-path-item" href="/install/requirements">"#)
        .assert_see_html(r#"<a class="sk-path-item" href="/install">"#);

    app.post("/install/greeting")
        .cookie("setupkit_token", &token)
        .form([("greeting", "Hello")])
        .await
        .assert_redirect_to("/install/finish");

    app.get("/install/greeting")
        .cookie("setupkit_token", &token)
        .await
        .assert_ok()
        .assert_see("Save changes")
        .assert_see("Keep it as it is");

    let saved = app
        .post("/install/greeting")
        .cookie("setupkit_token", &token)
        .form([("greeting", "Hi there")])
        .await;
    saved.assert_redirect_to("/install/finish");

    app.get("/install/finish")
        .cookie("setupkit_token", &token)
        .with_cookies_from(&saved)
        .await
        .assert_ok()
        .assert_see("Changes saved");

    Ok(())
}

struct WelcomeLink;

#[async_trait]
impl Handoff for WelcomeLink {
    async fn url(&self, context: &Context) -> laravel::Result<String> {
        Ok(format!("/home?from=setup&locale={}", context.locale()))
    }
}

struct BrokenLink;

#[async_trait]
impl Handoff for BrokenLink {
    async fn url(&self, _context: &Context) -> laravel::Result<String> {
        Err(laravel::Error::msg("no account to sign in"))
    }
}

async fn finish_with(app: &Application) -> laravel::Result<String> {
    let token = token().await?;
    app.post("/install/greeting")
        .cookie("setupkit_token", &token)
        .form([("greeting", "Hello")])
        .await
        .assert_redirect_to("/install/finish");

    Ok(app
        .get("/install/finish")
        .cookie("setupkit_token", &token)
        .await
        .assert_ok()
        .text())
}

fn create_with_handoff() -> Application {
    configure_with(SetupKit::new("Acme").step(Greeting).home("/home").handoff(WelcomeLink)).create()
}

fn create_with_broken_handoff() -> Application {
    configure_with(SetupKit::new("Acme").step(Greeting).home("/home").handoff(BrokenLink)).create()
}

#[laravel::test(app = create_with_handoff)]
async fn a_handoff_decides_where_the_finish_page_leads(app: Application) -> laravel::Result<()> {
    let page = finish_with(&app).await?;
    assert!(page.contains(r#"href="/home?from=setup&amp;locale=en""#), "{page}");

    Ok(())
}

#[laravel::test(app = create_with_broken_handoff)]
async fn a_failed_handoff_leads_home(app: Application) -> laravel::Result<()> {
    let page = finish_with(&app).await?;
    assert!(page.contains(r#"href="/home""#), "{page}");

    Ok(())
}

/// An application using the `.env` in `directory`, started the way the installer's own processes
/// are: with the empty APP_KEY the server started with in their environment.
fn start_with_env_file(directory: &std::path::Path) -> Application {
    let storage = directory.join("setupkit").to_string_lossy().into_owned();
    let env_file = directory.join(".env").to_string_lossy().into_owned();

    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(SetupKit::new("Acme").step(Greeting));
        })
        .with_envs([
            ("APP_KEY", ""),
            ("SETUPKIT_ENABLED", "true"),
            ("SETUPKIT_STORAGE", storage.as_str()),
            ("SETUPKIT_ENV_FILE", env_file.as_str()),
        ])
        .create()
}

#[laravel::test]
async fn the_key_generated_at_startup_is_the_one_every_later_process_uses() {
    let directory = std::env::temp_dir().join(format!("setupkit-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(".env"), "APP_NAME=Acme\nAPP_KEY=\n").unwrap();

    let server = start_with_env_file(&directory);
    let key = server.config().app.key.clone().expect("the installer generates a key");
    let saved = std::fs::read_to_string(directory.join(".env")).unwrap();
    assert_eq!(saved, format!("APP_NAME=Acme\nAPP_KEY={key}\n"));

    // Such as `migrate`, which the tables step runs while the server keeps its key.
    let migrate = start_with_env_file(&directory);
    assert_eq!(migrate.config().app.key.as_deref(), Some(key.as_str()));
    assert_eq!(std::fs::read_to_string(directory.join(".env")).unwrap(), saved);
}

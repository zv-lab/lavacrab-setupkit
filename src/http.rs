use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use laravel::container::{Inject, Registrar};
use laravel::cookie::{Cookie, SameSite};
use laravel::db::Migrations as MigrationSet;
use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::routing::Router;
use laravel::view::minijinja::value::Kwargs;
use serde::Serialize;

use crate::step::{CheckState, Context, FieldKind, Input, Rejection, Step, Width};
use crate::{FooterItem, Rail, Scheme, SetupKit, gate};

const TOKEN_COOKIE: &str = "setupkit_token";
const LOCALE_COOKIE: &str = "setupkit_locale";

pub(crate) fn register(kit: &SetupKit, app: &mut Registrar) {
    // Outside the `web` group: the session, its cookies and its CSRF token live in a database that
    // may not exist yet. The setup token and a same-origin check guard these routes instead.
    app.routing().routes(routes);
    app.routing().assets("setupkit", laravel::embed!("public"));
    app.views().namespace("setupkit", laravel::embed!("resources/views"));

    let translations = kit.inner.translations.clone();
    app.views().minijinja(move |environment| {
        let translations = translations.clone();
        environment.add_filter("t", move |text: String, locale: String, params: Kwargs| {
            let params: BTreeMap<String, String> = params
                .args()
                .filter_map(|name| Some((name.to_owned(), params.get::<String>(name).ok()?)))
                .collect();
            translations.translate(&locale, &text, &params)
        });
    });

    app.middleware().prepend(until_installed);
}

fn routes(route: &mut Router) {
    route.prefix("/install").group(|route| {
        route.get("/", welcome);
        route.post("/", verify);
        route.get("/finish", finish);
        route.get("/language/{code}", language);
        route.get("/{step}", show);
        route.post("/{step}", submit);
    });
}

/// Sends every page to the wizard until setup finishes, then keeps the wizard closed.
#[middleware]
pub async fn until_installed(kit: Inject<SetupKit>, request: Request, next: Next) -> Response {
    let path = request.path().to_owned();
    let in_wizard = path == "/install" || path.starts_with("/install/");

    if kit.inner.is_installed() {
        if in_wizard {
            return Redirect::to(kit.inner.home.as_str()).into_response();
        }
        return next.run(request).await;
    }

    let allowed = in_wizard
        || ["/vendor/setupkit/", "/build/"]
            .iter()
            .any(|prefix| path.starts_with(prefix))
        || ["/up", "/favicon.ico", "/robots.txt"].contains(&path.as_str());
    if allowed {
        return next.run(request).await;
    }

    if request.method() == "GET" && !request.wants_json() {
        return Redirect::to("/install").into_response();
    }

    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({ "message": "The application isn't installed yet." })),
    )
        .into_response()
}

/// The visitor's wizard language: the one they picked, else their browser's, else the first.
fn locale_of(kit: &SetupKit, request: &Request) -> String {
    let supported = |code: &str| kit.inner.locale(code).map(str::to_owned);

    request
        .cookie(LOCALE_COOKIE)
        .and_then(|code| supported(&code))
        .or_else(|| {
            request
                .header("accept-language")
                .unwrap_or_default()
                .split(',')
                .filter_map(|tag| tag.split([';', '-']).next())
                .find_map(|language| supported(language.trim()))
        })
        .unwrap_or_else(|| kit.inner.locales[0].0.clone())
}

fn has_token(kit: &SetupKit, request: &Request) -> bool {
    request
        .cookie(TOKEN_COOKIE)
        .is_some_and(|token| gate::verify(&kit.inner.runtime().storage, &token))
}

/// Browsers mark cross-site form posts; refuse them as CSRF protection would.
fn same_origin(request: &Request) -> bool {
    match request.header("sec-fetch-site") {
        Some(site) => matches!(site, "same-origin" | "none"),
        None => match (request.header("origin"), request.header("host")) {
            (Some(origin), Some(host)) => origin.split_once("://").is_some_and(|(_, rest)| rest == host),
            _ => true,
        },
    }
}

fn cookie(name: &'static str, value: String) -> Cookie {
    Cookie::new(name, value)
        .path("/install")
        .same_site(SameSite::Strict)
        .http_only(true)
        .max_age(1.days())
}

/// Reads an `application/x-www-form-urlencoded` body.
fn form(request: &Request) -> HashMap<String, String> {
    let body = request.content().map(|content| content.to_vec()).unwrap_or_default();
    let decode = |text: &str| {
        percent_encoding::percent_decode_str(&text.replace('+', " "))
            .decode_utf8_lossy()
            .into_owned()
    };

    String::from_utf8_lossy(&body)
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect()
}

fn context(kit: &SetupKit, request: &Request, migrations: &MigrationSet) -> Context {
    Context {
        installer: kit.clone(),
        locale: locale_of(kit, request),
        migrations: migrations.by_name().into_keys().collect(),
    }
}

/// The first step that isn't complete yet, by index.
async fn first_incomplete(steps: &[Arc<dyn Step>], context: &Context) -> laravel::Result<Option<usize>> {
    for (index, step) in steps.iter().enumerate() {
        if !step.is_complete(context).await? {
            return Ok(Some(index));
        }
    }

    Ok(None)
}

fn step_url(step: &dyn Step) -> String {
    format!("/install/{}", step.key())
}

/// Where the visitor goes after `open`, the first incomplete step.
fn next_url(steps: &[Arc<dyn Step>], open: Option<usize>) -> String {
    open.map_or_else(|| "/install/finish".to_owned(), |index| step_url(steps[index].as_ref()))
}

/// The frame around every page: brand, the path through setup, languages and the credit.
#[derive(Serialize)]
struct Layout {
    name: String,
    theme_css: String,
    scheme: Scheme,
    rail: Rail,
    stylesheets: Vec<String>,
    logo: Option<&'static str>,
    locale: String,
    language: String,
    languages: Vec<Language>,
    progress: Vec<Progress>,
    app: AppFooter,
    year: i16,
    credit: Credit,
}

/// What the application shows of its own at the foot of every page.
#[derive(Serialize)]
struct AppFooter {
    version: Option<String>,
    items: Vec<FooterItem>,
}

#[derive(Serialize)]
struct Language {
    code: String,
    label: String,
    url: String,
    flag: Option<String>,
    current: bool,
}

#[derive(Serialize)]
struct Progress {
    title: String,
    state: &'static str,
}

#[derive(Serialize)]
struct Credit {
    name: &'static str,
    version: &'static str,
    url: Option<&'static str>,
}

/// Where the visitor is in setup. The path starts with the setup token, then each step.
#[derive(Clone, Copy)]
enum Position {
    /// Entering the setup token; the steps stay closed.
    Locked,
    /// The token checked out; steps before `open` are complete.
    Verified {
        open: usize,
    },
    /// On step `current`, with steps before `open` complete.
    Step {
        current: usize,
        open: usize,
    },
    Finished,
}

impl Position {
    fn state(self, index: usize) -> &'static str {
        match self {
            Position::Locked => "upcoming",
            Position::Finished => "done",
            Position::Verified { open } if index < open => "done",
            Position::Verified { .. } => "upcoming",
            Position::Step { current, .. } if index == current => "current",
            Position::Step { open, .. } if index < open => "done",
            Position::Step { .. } => "upcoming",
        }
    }
}

fn layout(context: &Context, steps: &[Arc<dyn Step>], position: Position) -> Layout {
    let inner = &context.installer.inner;

    let mut progress = vec![Progress {
        title: context.translate("Setup token"),
        state: match position {
            Position::Locked => "current",
            _ => "done",
        },
    }];
    progress.extend(steps.iter().enumerate().map(|(index, step)| Progress {
        title: context.translate(step.title()),
        state: position.state(index),
    }));

    Layout {
        name: inner.name.clone(),
        theme_css: inner.theme.css(),
        scheme: inner.theme.scheme,
        rail: inner.theme.rail,
        stylesheets: inner.theme.stylesheets.clone(),
        logo: inner.logo,
        locale: context.locale.clone(),
        language: inner
            .locales
            .iter()
            .find(|(code, _)| *code == context.locale)
            .map_or_else(|| context.locale.clone(), |(_, label)| label.clone()),
        languages: inner
            .locales
            .iter()
            .map(|(code, label)| Language {
                code: code.clone(),
                label: label.clone(),
                url: format!("/install/language/{code}"),
                flag: inner.flags.get(code).cloned(),
                current: *code == context.locale,
            })
            .collect(),
        progress,
        app: AppFooter {
            version: inner.version.clone(),
            items: inner.footer.clone(),
        },
        year: laravel::now().year(),
        credit: Credit {
            name: "LavaCrab SetupKit",
            version: env!("CARGO_PKG_VERSION"),
            url: option_env!("CARGO_PKG_REPOSITORY").filter(|url| !url.is_empty()),
        },
    }
}

#[derive(Serialize)]
struct WelcomePage {
    #[serde(flatten)]
    layout: Layout,
    total: usize,
    verified: bool,
    token: String,
    error: Option<String>,
    token_hint: String,
    next_url: String,
    next_title: String,
}

async fn welcome_page(
    kit: &SetupKit,
    context: &Context,
    verified: bool,
    token: String,
    error: Option<String>,
) -> laravel::Result<Response> {
    let steps = kit.inner.steps();
    let open = first_incomplete(&steps, context).await?;
    let position = if verified {
        Position::Verified {
            open: open.unwrap_or(steps.len()),
        }
    } else {
        Position::Locked
    };

    let page = WelcomePage {
        layout: layout(context, &steps, position),
        total: steps.len() + 1,
        verified,
        token,
        token_hint: format!("{} setupkit:token", binary_name()),
        next_url: next_url(&steps, open),
        next_title: open.map_or_else(
            || context.translate("Finish"),
            |index| context.translate(steps[index].title()),
        ),
        error,
    };
    let status = if page.error.is_some() {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::OK
    };

    Ok(view("setupkit::welcome", page).with_status(status).into_response())
}

fn binary_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .map_or_else(|| "./app".to_owned(), |name| format!("./{name}"))
}

/// `GET /install`: the setup token, or confirmation that this browser already has it. An
/// application that was set up some other way finishes here without either.
pub async fn welcome(
    kit: Inject<SetupKit>,
    migrations: Inject<MigrationSet>,
    request: Request,
) -> laravel::Result<Response> {
    let context = context(&kit, &request, &migrations);
    let steps = kit.inner.steps();

    if first_incomplete(&steps, &context).await?.is_none() {
        kit.inner.mark_installed()?;
        return Ok(Redirect::to(kit.inner.home.as_str()).into_response());
    }

    welcome_page(&kit, &context, has_token(&kit, &request), String::new(), None).await
}

/// `POST /install`: checks the token, then confirms it before the first step opens.
pub async fn verify(
    kit: Inject<SetupKit>,
    migrations: Inject<MigrationSet>,
    request: Request,
) -> laravel::Result<Response> {
    if !same_origin(&request) {
        laravel::abort!(403);
    }

    let context = context(&kit, &request, &migrations);
    let token = form(&request).remove("token").unwrap_or_default().trim().to_owned();

    if token.is_empty() || !gate::verify(&kit.inner.runtime().storage, &token) {
        let message = if token.is_empty() {
            "Enter the setup token."
        } else {
            "That setup token doesn't match. Compare it with the server log and try again."
        };
        return welcome_page(&kit, &context, false, token, Some(context.translate(message))).await;
    }

    Ok(Redirect::to("/install")
        .with_cookie(cookie(TOKEN_COOKIE, token))
        .into_response())
}

/// `GET /install/language/{code}`: switches the wizard's language and returns to the page.
pub async fn language(kit: Inject<SetupKit>, Params(code): Params<String>, request: Request) -> Response {
    let back = request
        .header("referer")
        .and_then(|referer| referer.split_once("://").map(|(_, rest)| rest.to_owned()))
        .and_then(|rest| rest.find('/').map(|slash| rest[slash..].to_owned()))
        .filter(|path| path.starts_with("/install") && !path.starts_with("/install/language/"))
        .unwrap_or_else(|| "/install".to_owned());

    match kit.inner.locale(&code) {
        Some(code) => Redirect::to(back)
            .with_cookie(cookie(LOCALE_COOKIE, code.to_owned()))
            .into_response(),
        None => Redirect::to(back).into_response(),
    }
}

#[derive(Serialize)]
struct StepPage {
    #[serde(flatten)]
    layout: Layout,
    key: &'static str,
    number: usize,
    total: usize,
    title: String,
    description: String,
    action: String,
    complete: bool,
    next_url: String,
    checks: Vec<CheckView>,
    fields: Vec<FieldView>,
    error: Option<String>,
    error_detail: Option<String>,
}

#[derive(Serialize)]
struct CheckView {
    label: String,
    lines: Vec<String>,
    state: CheckState,
}

#[derive(Serialize)]
struct FieldView {
    name: &'static str,
    label: String,
    kind: FieldKind,
    value: String,
    help: Option<String>,
    required: bool,
    autocomplete: Option<&'static str>,
    options: Vec<(String, String)>,
    width: Width,
    error: Option<String>,
}

/// Finds the step at `key`, or where the visitor should be instead.
async fn locate(
    kit: &SetupKit,
    context: &Context,
    key: &str,
) -> laravel::Result<Result<(usize, Vec<Arc<dyn Step>>, usize), Response>> {
    let steps = kit.inner.steps();
    let Some(index) = steps.iter().position(|step| step.key() == key) else {
        laravel::abort!(404);
    };

    // Steps open in order, so the tables never come before the database.
    let open = first_incomplete(&steps, context).await?.unwrap_or(steps.len());
    if index > open {
        return Ok(Err(Redirect::to(step_url(steps[open].as_ref())).into_response()));
    }

    Ok(Ok((index, steps, open)))
}

async fn render_step(
    context: &Context,
    steps: &[Arc<dyn Step>],
    index: usize,
    open: usize,
    input: Option<&Input>,
    rejection: Option<Rejection>,
) -> laravel::Result<Response> {
    let step = &steps[index];
    let inner = &context.installer.inner;
    let rejection = rejection.unwrap_or_default();
    let translate_with = |text: &str| inner.translations.translate(&context.locale, text, &rejection.params);

    let checks = step.checks(context).await?;
    let fields = step.fields(context).await?;

    let page = StepPage {
        layout: layout(context, steps, Position::Step { current: index, open }),
        key: step.key(),
        // The setup token is the first entry of the path.
        number: index + 2,
        total: steps.len() + 1,
        title: context.translate(step.title()),
        description: context.translate(step.description()),
        action: context.translate(step.action()),
        complete: index < open,
        next_url: steps
            .get(index + 1)
            .map_or_else(|| "/install/finish".to_owned(), |next| step_url(next.as_ref())),
        checks: checks
            .into_iter()
            .map(|check| CheckView {
                label: context.translate(&check.label),
                lines: check
                    .detail
                    .map(|detail| detail.lines().map(str::to_owned).collect())
                    .unwrap_or_default(),
                state: check.state,
            })
            .collect(),
        fields: fields
            .into_iter()
            .map(|field| FieldView {
                name: field.name,
                label: context.translate(field.label),
                kind: field.kind,
                // Passwords never travel back to the browser.
                value: match (field.kind, input) {
                    (FieldKind::Password, _) => String::new(),
                    (_, Some(input)) => input.get(field.name).to_owned(),
                    (_, None) => field.value,
                },
                help: field.help.map(|help| context.translate(help)),
                required: field.required,
                autocomplete: field.autocomplete,
                options: field
                    .options
                    .into_iter()
                    .map(|(value, label)| (value, context.translate(&label)))
                    .collect(),
                width: field.width,
                error: rejection.fields.get(field.name).map(|message| translate_with(message)),
            })
            .collect(),
        error: rejection.message.as_deref().map(translate_with),
        error_detail: rejection.detail.clone(),
    };

    let status = if page.error.is_some() || page.fields.iter().any(|field| field.error.is_some()) {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::OK
    };

    Ok(view("setupkit::step", page).with_status(status).into_response())
}

/// `GET /install/{step}`
pub async fn show(
    kit: Inject<SetupKit>,
    migrations: Inject<MigrationSet>,
    Params(key): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    if !has_token(&kit, &request) {
        return Ok(Redirect::to("/install").into_response());
    }

    let context = context(&kit, &request, &migrations);
    match locate(&kit, &context, &key).await? {
        Ok((index, steps, open)) => render_step(&context, &steps, index, open, None, None).await,
        Err(redirect) => Ok(redirect),
    }
}

/// `POST /install/{step}`: runs the step, then moves on to the next open one.
pub async fn submit(
    kit: Inject<SetupKit>,
    migrations: Inject<MigrationSet>,
    Params(key): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    if !has_token(&kit, &request) {
        return Ok(Redirect::to("/install").into_response());
    }
    if !same_origin(&request) {
        laravel::abort!(403);
    }

    let context = context(&kit, &request, &migrations);
    let (index, steps, open) = match locate(&kit, &context, &key).await? {
        Ok(found) => found,
        Err(redirect) => return Ok(redirect),
    };

    let input = Input::new(form(&request));
    if let Err(rejection) = steps[index].run(&context, &input).await {
        return render_step(&context, &steps, index, open, Some(&input), Some(rejection)).await;
    }

    let open = first_incomplete(&steps, &context).await?;
    Ok(Redirect::to(next_url(&steps, open)).into_response())
}

#[derive(Serialize)]
struct DonePage {
    #[serde(flatten)]
    layout: Layout,
    home: String,
    restart: bool,
}

/// `GET /install/finish`: once every step is complete, closes the wizard for good.
pub async fn finish(
    kit: Inject<SetupKit>,
    migrations: Inject<MigrationSet>,
    request: Request,
) -> laravel::Result<Response> {
    if !has_token(&kit, &request) {
        return Ok(Redirect::to("/install").into_response());
    }

    let context = context(&kit, &request, &migrations);
    let steps = kit.inner.steps();
    if let Some(index) = first_incomplete(&steps, &context).await? {
        return Ok(Redirect::to(step_url(steps[index].as_ref())).into_response());
    }

    kit.inner.mark_installed()?;

    let page = DonePage {
        layout: layout(&context, &steps, Position::Finished),
        home: kit.inner.home.clone(),
        restart: !kit.inner.drivers.is_empty(),
    };

    Ok(view("setupkit::done", page)
        .into_response()
        .without_cookie(Cookie::new(TOKEN_COOKIE, "").path("/install")))
}

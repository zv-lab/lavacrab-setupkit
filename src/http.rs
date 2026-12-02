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
use crate::{FooterItem, Rail, Scheme, SetupKit, Toasts, gate};

const TOKEN_COOKIE: &str = "setupkit_token";
const LOCALE_COOKIE: &str = "setupkit_locale";
/// Names what just finished (`token`, a step's key, or `saved` for a step run again) for the
/// next page to announce.
const NOTICE_COOKIE: &str = "setupkit_notice";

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
        secure: request.is_secure(),
        host: request.host(),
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
    toasts: Option<ToastSetup>,
}

/// What the page script needs to show toasts, or `None` when the theme turns them off.
#[derive(Serialize)]
struct ToastSetup {
    position: Toasts,
    theme: &'static str,
    labels: ToastLabels,
    show: Option<Toast>,
}

#[derive(Serialize)]
struct ToastLabels {
    region: String,
    dismiss: String,
}

/// One toast for the page to show as it opens.
#[derive(Serialize)]
struct Toast {
    #[serde(rename = "type")]
    kind: &'static str,
    title: String,
}

impl Toast {
    fn success(title: String) -> Self {
        Self { kind: "success", title }
    }

    fn error(title: String) -> Self {
        Self { kind: "error", title }
    }
}

impl Layout {
    fn announce(&mut self, toast: Option<Toast>) {
        if let Some(setup) = &mut self.toasts {
            setup.show = toast;
        }
    }
}

/// The notice the previous request left, as a toast in the visitor's language.
fn notice(context: &Context, steps: &[Arc<dyn Step>], request: &Request) -> Option<Toast> {
    let key = request.cookie(NOTICE_COOKIE)?;
    match key.as_str() {
        "token" => return Some(Toast::success(context.translate("Setup token verified"))),
        "saved" => return Some(Toast::success(context.translate("Changes saved"))),
        _ => {}
    }
    let step = steps.iter().find(|step| step.key() == key)?;
    let params = BTreeMap::from([("step".to_owned(), context.translate(step.title()))]);
    Some(Toast::success(context.installer.inner.translations.translate(
        &context.locale,
        step.done(),
        &params,
    )))
}

/// A notice cookie for the next page; it lives just long enough to follow a redirect.
fn notice_cookie(key: &str) -> Cookie {
    Cookie::new(NOTICE_COOKIE, key.to_owned())
        .path("/install")
        .same_site(SameSite::Strict)
        .http_only(true)
        .max_age(1.minutes())
}

/// Drops the notice once a page has shown it.
fn consume_notice(request: &Request, response: Response) -> Response {
    if request.cookie(NOTICE_COOKIE).is_some() {
        response.without_cookie(Cookie::new(NOTICE_COOKIE, "").path("/install"))
    } else {
        response
    }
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
    /// Set for the steps the visitor may go back to, and the one that is open.
    url: Option<String>,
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
    /// Whether the visitor may open step `index` from here: any step up to the open one.
    fn reachable(self, index: usize) -> bool {
        match self {
            Position::Locked | Position::Finished => false,
            Position::Verified { open } => index <= open,
            Position::Step { current, open } => index <= open && index != current,
        }
    }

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
        url: matches!(position, Position::Step { .. }).then(|| "/install".to_owned()),
    }];
    progress.extend(steps.iter().enumerate().map(|(index, step)| Progress {
        title: context.translate(step.title()),
        state: position.state(index),
        url: position.reachable(index).then(|| step_url(step.as_ref())),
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
        toasts: (inner.theme.toasts != Toasts::Off).then(|| ToastSetup {
            position: inner.theme.toasts,
            theme: match inner.theme.scheme {
                Scheme::Light => "light",
                Scheme::Dark => "dark",
                Scheme::Auto => "system",
            },
            labels: ToastLabels {
                region: context.translate("Notifications"),
                dismiss: context.translate("Dismiss notification"),
            },
            show: None,
        }),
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
    notice: Option<Toast>,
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

    let mut page = WelcomePage {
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
        page.layout
            .announce(Some(Toast::error(context.translate("Check the highlighted fields."))));
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        page.layout.announce(notice);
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

    let notice = notice(&context, &steps, &request);
    let page = welcome_page(&kit, &context, has_token(&kit, &request), String::new(), None, notice).await?;
    Ok(consume_notice(&request, page))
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
        return welcome_page(&kit, &context, false, token, Some(context.translate(message)), None).await;
    }

    Ok(Redirect::to("/install")
        .with_cookie(cookie(TOKEN_COOKIE, token))
        .with_cookie(notice_cookie("token"))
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
    back_url: String,
    back_title: String,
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
    options: Vec<ChoiceView>,
    width: Width,
    error: Option<String>,
    placeholder: Option<String>,
    class: Option<String>,
    rows: u8,
    attributes: Vec<(String, String)>,
    /// The view that draws the control.
    view: String,
}

#[derive(Serialize)]
struct ChoiceView {
    value: String,
    label: String,
    hint: Option<String>,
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
    notice: Option<Toast>,
) -> laravel::Result<Response> {
    let step = &steps[index];
    let inner = &context.installer.inner;
    let rejection = rejection.unwrap_or_default();
    let translate_with = |text: &str| inner.translations.translate(&context.locale, text, &rejection.params);

    let checks = step.checks(context).await?;
    let fields = step.fields(context).await?;

    let mut page = StepPage {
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
        back_url: index
            .checked_sub(1)
            .map_or_else(|| "/install".to_owned(), |previous| step_url(steps[previous].as_ref())),
        back_title: index.checked_sub(1).map_or_else(
            || context.translate("Setup token"),
            |previous| context.translate(steps[previous].title()),
        ),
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
                    .map(|choice| ChoiceView {
                        label: context.translate(&choice.label),
                        hint: choice.hint.map(|hint| context.translate(&hint)),
                        value: choice.value,
                    })
                    .collect(),
                width: field.width,
                error: rejection.fields.get(field.name).map(|message| translate_with(message)),
                placeholder: field.placeholder.map(|placeholder| context.translate(placeholder)),
                class: field.class,
                rows: field.rows,
                attributes: field.attributes,
                view: field.view.unwrap_or_else(|| field.kind.view().to_owned()),
            })
            .collect(),
        error: rejection.message.as_deref().map(translate_with),
        error_detail: rejection.detail.clone(),
    };

    let status = if page.error.is_some() {
        page.layout.announce(Some(Toast::error(
            context.translate("This step didn't finish. See why below."),
        )));
        StatusCode::UNPROCESSABLE_ENTITY
    } else if page.fields.iter().any(|field| field.error.is_some()) {
        page.layout
            .announce(Some(Toast::error(context.translate("Check the highlighted fields."))));
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        page.layout.announce(notice);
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
        Ok((index, steps, open)) => {
            let notice = notice(&context, &steps, &request);
            let page = render_step(&context, &steps, index, open, None, None, notice).await?;
            Ok(consume_notice(&request, page))
        }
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
        return render_step(&context, &steps, index, open, Some(&input), Some(rejection), None).await;
    }

    // A step run again after going back says so, rather than announcing it for the first time.
    let notice = if index < open { "saved" } else { steps[index].key() };
    let open = first_incomplete(&steps, &context).await?;
    Ok(Redirect::to(next_url(&steps, open))
        .with_cookie(notice_cookie(notice))
        .into_response())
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

    let home = match &kit.inner.handoff {
        Some(handoff) => handoff.url(&context).await.unwrap_or_else(|error| {
            tracing::warn!(%error, "The setup handoff failed; the finish page links home instead");
            kit.inner.home.clone()
        }),
        None => kit.inner.home.clone(),
    };

    let mut page = DonePage {
        layout: layout(&context, &steps, Position::Finished),
        home,
        restart: !kit.inner.drivers.is_empty(),
    };

    page.layout.announce(notice(&context, &steps, &request));

    let response = view("setupkit::done", page)
        .into_response()
        .without_cookie(Cookie::new(TOKEN_COOKIE, "").path("/install"));
    Ok(consume_notice(&request, response))
}

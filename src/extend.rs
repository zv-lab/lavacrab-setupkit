//! Ways an application shapes the wizard beyond adding steps: extensions that bundle changes,
//! steps placed among the built-in ones, new wording for any step, and extra requirements.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{Check, Context, Field, Input, Rejection, SetupKit, Step};

/// A reusable bundle of changes to the wizard, such as an optional step together with the
/// requirement it relies on. Apply one with [`SetupKit::extend`].
///
/// ```ignore
/// struct DemoData;
///
/// impl Extension for DemoData {
///     fn extend(self, kit: SetupKit) -> SetupKit {
///         kit.step_after("account", ImportDemo)
///     }
/// }
///
/// SetupKit::new("Acme").extend(DemoData)
/// ```
pub trait Extension {
    fn extend(self, kit: SetupKit) -> SetupKit;
}

/// Something the server must have before setup goes on, checked on the requirements step
/// beside the built-in checks. Add one with [`SetupKit::requirement`].
#[async_trait::async_trait]
pub trait Requirement: Send + Sync + 'static {
    async fn check(&self, context: &Context) -> laravel::Result<Check>;
}

/// Where the finish page's button leads, worked out as setup ends: such as a one-time link
/// that signs the first account in, so nobody types the password they have just chosen. Set it
/// with [`SetupKit::handoff`]; without one, the button opens [`SetupKit::home`].
///
/// The finish page only opens in the browser that holds the setup token, so a link made here
/// reaches nobody else. Keep it short-lived and good for one use all the same.
#[async_trait::async_trait]
pub trait Handoff: Send + Sync + 'static {
    async fn url(&self, context: &Context) -> laravel::Result<String>;
}

/// New wording for a step, including the built-in ones. Text is English and gets translated
/// like the step's own. Apply it with [`SetupKit::relabel`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Labels {
    pub(crate) title: Option<&'static str>,
    pub(crate) description: Option<&'static str>,
    pub(crate) action: Option<&'static str>,
    pub(crate) done: Option<&'static str>,
}

impl Labels {
    pub fn new() -> Self {
        Self::default()
    }

    /// The step's name in the path through setup and at the top of its page.
    pub fn title(mut self, title: &'static str) -> Self {
        self.title = Some(title);
        self
    }

    /// The line under the step's title.
    pub fn description(mut self, description: &'static str) -> Self {
        self.description = Some(description);
        self
    }

    /// The label of the button that runs the step.
    pub fn action(mut self, action: &'static str) -> Self {
        self.action = Some(action);
        self
    }

    /// What the toast says once the step has run.
    pub fn done(mut self, done: &'static str) -> Self {
        self.done = Some(done);
        self
    }
}

/// Where a step goes relative to another step's key.
#[derive(Clone)]
pub(crate) enum Placement {
    Before(&'static str),
    After(&'static str),
}

/// Lays out the steps: the built-in ones, then the application's own in order, then the steps
/// placed beside another, then new wording.
pub(crate) fn arrange(
    mut steps: Vec<Arc<dyn Step>>,
    placed: &[(Placement, Arc<dyn Step>)],
    labels: &HashMap<&'static str, Labels>,
) -> Result<Vec<Arc<dyn Step>>, String> {
    for (placement, step) in placed {
        let anchor = match placement {
            Placement::Before(key) | Placement::After(key) => *key,
        };
        let Some(index) = steps.iter().position(|step| step.key() == anchor) else {
            return Err(format!(
                "the setup wizard can't place step `{}` beside `{anchor}`: there is no step with that key",
                step.key()
            ));
        };
        let index = match placement {
            Placement::Before(_) => index,
            Placement::After(_) => index + 1,
        };
        steps.insert(index, step.clone());
    }

    for (index, step) in steps.iter().enumerate() {
        if steps[..index].iter().any(|earlier| earlier.key() == step.key()) {
            return Err(format!("the setup wizard has two steps with the key `{}`", step.key()));
        }
    }

    if let Some(key) = labels.keys().find(|key| !steps.iter().any(|step| step.key() == **key)) {
        return Err(format!(
            "the setup wizard can't relabel `{key}`: there is no step with that key"
        ));
    }

    Ok(steps
        .into_iter()
        .map(|step| match labels.get(step.key()) {
            Some(labels) => Arc::new(Relabeled { step, labels: *labels }) as Arc<dyn Step>,
            None => step,
        })
        .collect())
}

/// A step with some of its wording replaced.
struct Relabeled {
    step: Arc<dyn Step>,
    labels: Labels,
}

#[async_trait::async_trait]
impl Step for Relabeled {
    fn key(&self) -> &'static str {
        self.step.key()
    }

    fn title(&self) -> &'static str {
        self.labels.title.unwrap_or_else(|| self.step.title())
    }

    fn description(&self) -> &'static str {
        self.labels.description.unwrap_or_else(|| self.step.description())
    }

    fn action(&self) -> &'static str {
        self.labels.action.unwrap_or_else(|| self.step.action())
    }

    fn done(&self) -> &'static str {
        self.labels.done.unwrap_or_else(|| self.step.done())
    }

    async fn fields(&self, context: &Context) -> laravel::Result<Vec<Field>> {
        self.step.fields(context).await
    }

    async fn checks(&self, context: &Context) -> laravel::Result<Vec<Check>> {
        self.step.checks(context).await
    }

    async fn is_complete(&self, context: &Context) -> laravel::Result<bool> {
        self.step.is_complete(context).await
    }

    async fn run(&self, context: &Context, input: &Input) -> Result<(), Rejection> {
        self.step.run(context, input).await
    }
}

/// Requires the wizard to be opened over HTTPS before anyone types a database or account
/// password into it. Setting up on the same computer, through `localhost`, is allowed as is.
///
/// Behind a load balancer that ends TLS, trust it as a proxy so the application sees the
/// original scheme.
#[derive(Debug, Clone, Copy, Default)]
pub struct RequireHttps;

#[async_trait::async_trait]
impl Requirement for RequireHttps {
    async fn check(&self, context: &Context) -> laravel::Result<Check> {
        let check = Check::new(
            "The wizard is served over HTTPS",
            context.is_secure() || context.is_local(),
        );
        Ok(if context.is_secure() {
            check.detail(context.host())
        } else if context.is_local() {
            check.detail(context.translate("Not needed while setting up on this computer."))
        } else {
            check.detail(
                context
                    .translate("Open https://:host/install instead, so passwords don't cross the network in the clear.")
                    .replace(":host", context.host()),
            )
        })
    }
}

impl Extension for RequireHttps {
    fn extend(self, kit: SetupKit) -> SetupKit {
        kit.requirement(self)
    }
}

use serde::Serialize;

/// How the wizard looks, so it can match the application it sets up.
///
/// Every value becomes a `--sk-*` CSS custom property, so a stylesheet added with
/// [`stylesheet`](Theme::stylesheet) can adjust anything the builder doesn't cover.
///
/// ```
/// use lavacrab_setupkit::{Rail, Scheme, Theme};
///
/// let theme = Theme::new()
///     .accent("#7c3aed")
///     .font("Inter, system-ui, sans-serif")
///     .radius(8)
///     .scheme(Scheme::Auto)
///     .rail(Rail::Surface)
///     .stylesheet("/css/setup.css");
/// ```
#[derive(Debug, Clone)]
pub struct Theme {
    accent: String,
    accent_contrast: Option<String>,
    font: Option<String>,
    mono_font: Option<String>,
    radius: Option<u16>,
    pub(crate) scheme: Scheme,
    pub(crate) rail: Rail,
    pub(crate) toasts: Toasts,
    pub(crate) stylesheets: Vec<String>,
}

/// Light, dark, or following the visitor's system setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    #[default]
    Light,
    Dark,
    Auto,
}

/// The look of the column with the path through setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Rail {
    /// Filled with the accent color.
    #[default]
    Accent,
    /// A quiet tint of the page, with the accent on the steps only.
    Surface,
}

/// Where toasts appear. While they are on, forms are sent in the background so one toast can
/// morph from "Connecting…" into how the step went, without reloading the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Toasts {
    TopLeft,
    #[default]
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
    /// No toasts: forms post the ordinary way and each page reports on itself.
    Off,
}

impl Default for Theme {
    fn default() -> Self {
        Self::new()
    }
}

impl Theme {
    pub fn new() -> Self {
        Self {
            accent: "#2f5ff0".to_owned(),
            accent_contrast: None,
            font: None,
            mono_font: None,
            radius: None,
            scheme: Scheme::Light,
            rail: Rail::Accent,
            toasts: Toasts::TopCenter,
            stylesheets: Vec::new(),
        }
    }

    /// The color of buttons, links and the rail, such as `#2f5ff0`.
    pub fn accent(mut self, color: &str) -> Self {
        self.accent = hex(color, "accent");
        self
    }

    /// The color of text on the accent, white by default. Set a dark one for a light accent.
    pub fn accent_contrast(mut self, color: &str) -> Self {
        self.accent_contrast = Some(hex(color, "accent contrast"));
        self
    }

    /// The font stack for all text, such as `Inter, system-ui, sans-serif`. Load web fonts in a
    /// [stylesheet](Self::stylesheet) or the `partials/head` view.
    pub fn font(mut self, stack: &str) -> Self {
        self.font = Some(font(stack));
        self
    }

    /// The font stack for the setup token and technical details.
    pub fn mono_font(mut self, stack: &str) -> Self {
        self.mono_font = Some(font(stack));
        self
    }

    /// The corner radius of fields, buttons and panels in pixels; the frame scales with it.
    pub fn radius(mut self, pixels: u16) -> Self {
        self.radius = Some(pixels);
        self
    }

    pub fn scheme(mut self, scheme: Scheme) -> Self {
        self.scheme = scheme;
        self
    }

    pub fn rail(mut self, rail: Rail) -> Self {
        self.rail = rail;
        self
    }

    /// Where the toasts that report each step appear, or [`Toasts::Off`] for none.
    pub fn toasts(mut self, toasts: Toasts) -> Self {
        self.toasts = toasts;
        self
    }

    /// A stylesheet loaded after the wizard's own, such as `/css/setup.css` from the
    /// application's `public` directory. Its rules win over the defaults of the same selector.
    pub fn stylesheet(mut self, url: &str) -> Self {
        assert!(
            !url.is_empty() && !url.contains(['"', '\'', '<', '>', ' ', '\n']),
            "the setup wizard's stylesheet must be a plain URL, such as /css/setup.css"
        );
        self.stylesheets.push(url.to_owned());
        self
    }

    /// The custom properties the builder sets, for a `<style>` element. Every value was checked
    /// when it was set, so none can close the element or start another rule.
    pub(crate) fn css(&self) -> String {
        let mut properties = vec![format!("--sk-accent: {}", self.accent)];
        if let Some(contrast) = &self.accent_contrast {
            properties.push(format!("--sk-accent-contrast: {contrast}"));
        }
        if let Some(font) = &self.font {
            properties.push(format!("--sk-font: {font}"));
        }
        if let Some(font) = &self.mono_font {
            properties.push(format!("--sk-mono: {font}"));
        }
        if let Some(radius) = self.radius {
            properties.push(format!("--sk-radius: {radius}px"));
        }

        format!(".sk {{ {}; }}", properties.join("; "))
    }
}

fn hex(color: &str, what: &str) -> String {
    let digits = color.strip_prefix('#').unwrap_or_default();
    assert!(
        matches!(digits.len(), 3 | 4 | 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit()),
        "the setup wizard's {what} must be a hex color such as #2f5ff0, not `{color}`"
    );
    color.to_owned()
}

fn font(stack: &str) -> String {
    assert!(
        !stack.trim().is_empty() && !stack.contains([';', '{', '}', '<', '>', '\\', '\n', '\r']),
        "the setup wizard's font must be a font stack such as `Inter, sans-serif`, not `{stack}`"
    );
    stack.to_owned()
}

#[cfg(test)]
mod tests {
    use super::{Rail, Scheme, Theme};

    #[test]
    fn the_builder_becomes_custom_properties() {
        let theme = Theme::new()
            .accent("#7c3aed")
            .accent_contrast("#111")
            .font("'Inter', sans-serif")
            .radius(6)
            .scheme(Scheme::Auto)
            .rail(Rail::Surface);

        assert_eq!(
            theme.css(),
            ".sk { --sk-accent: #7c3aed; --sk-accent-contrast: #111; --sk-font: 'Inter', sans-serif; --sk-radius: 6px; }"
        );
        assert_eq!(Theme::new().css(), ".sk { --sk-accent: #2f5ff0; }");
    }

    #[test]
    #[should_panic(expected = "hex color")]
    fn an_accent_must_be_a_hex_color() {
        let _ = Theme::new().accent("red; } body { display: none");
    }

    #[test]
    #[should_panic(expected = "font stack")]
    fn a_font_cannot_close_the_rule() {
        let _ = Theme::new().font("Inter; } </style><script>");
    }

    #[test]
    #[should_panic(expected = "plain URL")]
    fn a_stylesheet_must_be_a_plain_url() {
        let _ = Theme::new().stylesheet("/x.css\" onload=\"alert(1)");
    }
}

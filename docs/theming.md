# Theming

There are three levels, from a few lines to full control.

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

Colors are written with `light-dark()`, so one value can serve both schemes: `--sk-paper: light-dark(#f4f4f5, #09090b)`. The body also carries `data-scheme`, `data-rail` and `data-page` (`welcome`, `step-<key>` or `done`) for rules that only apply to one of them. The full list of tokens is at the top of [`public/setupkit.css`](../public/setupkit.css).

**3. Your own templates.** Copy any view from [`resources/views`](../resources/views) into your application at `resources/views/vendor/setupkit/` and change it; the copy wins over the one SetupKit embeds. The layout is split so you rarely need to copy much:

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

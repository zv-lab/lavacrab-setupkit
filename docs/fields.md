# Fields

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

Every wrapper carries `sk-field is-<kind>` and `data-kind`, so `.sk-field.is-radio .sk-choices { grid-template-columns: 1fr; }` stacks one group's options, for example. To change a component's markup, copy its view from [`resources/views/fields`](../resources/views/fields) to `resources/views/vendor/setupkit/fields/`. A custom field's view receives `field` and `id`, and can `{% include "setupkit::fields.attributes" %}` to carry the name, state and attributes every control has.

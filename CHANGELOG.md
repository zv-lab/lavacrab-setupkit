# Changelog

## 0.2.0 (2026-12-04)

- Requires `laravel-rust` 0.2.

## 0.1.0 (2026-12-04)

- First release: setup token, requirements, database and migration steps, application steps, English and Indonesian, a searchable language menu with flags, and theming through `Theme`, `--sk-*` design tokens overridable partial views, the application's version, lines and links in the footer, toasts that morph from loading into each step's outcome, and extensions: steps placed among the built-in ones, `Labels` to reword any step, custom `Requirement`s with `RequireHttps` included, remembered choices, and styled field components: text, URL, textarea, select, radio, checkbox and custom views, restyled through `--sk-field-*` tokens. Database errors point at the field to fix in plain words, and forms refuse a second press while the first is on its way, visitors can go back to any finished step from the rail or a back link and save changes to it, a `Handoff` decides where the finish page leads (such as a one-time sign-in link), and the finish page sits in the middle of the stage.

# Server-driven UI (SDUI)

A portal's server builds a screen as JSON; the web portal and the mobile app render it with their own components. One
format, three runtimes:

| Package | Path | Use |
| --- | --- | --- |
| `dashapp-sdui` (Rust) | `rust/` | Builders (`ui.rs`), forms and their requests (`forms.rs`), the types, and `check()`, which finds mistakes before a screen is sent |
| `@dashapp/sdui` (React + MUI) | `web/` | `SduiScreen`, the component registry, signals, the action runner and the signal feed |
| `sdui-core` (Kotlin Multiplatform) | `kotlin/sdui-core` | Parsing, signals, templates, conditions, the action runner and the signal feed |
| `sdui-compose` (Compose Multiplatform) | `kotlin/sdui-compose` | The Compose renderer and the website theme (light and dark) |

## Screen

```jsonc
{
  "schema": 1,
  "id": "project-42",
  "title": "Website rebuild",
  "state": { "tab": "milestones", "ms.title": "", "ms.busy": false, "ms.errors": {} },  // state signals
  "root": { "type": "column", "children": [ … ] },
  "on": { "project.updated": [{ "type": "reload" }] },  // server signals: exact, "family.*" or "*"
  "refresh": 15                                          // optional: loads itself again every 5 to 300 seconds
}
```

Every node has `type` and may have `id`, `children`, `visibleWhen` and `enabledWhen` (a condition). Unknown types render
nothing, so an older app keeps working when the server adds a component.

## Components

| Type | Props |
| --- | --- |
| `column`, `row` | `children`, `gap`; a row may `wrap`, and a child with `grow` takes the free space |
| `grid` | `children`, `min` (column width in px), `gap` |
| `card` | `title?`, `children` |
| `section` | `title`, `children`, `actions` (nodes on the right of the title) |
| `text` | `text`, `style`: title, heading, body, caption, label, mono |
| `badge` | `text`, `tone` |
| `image` | `url` (https, or `/api/…` fetched with the sign-in, which no other host gets), `alt` (required), `ratio?` width / height (4/3), `fit?` cover (default) or contain. Shows `alt` when the picture does not come |
| `qr` | `text` (at most 300 bytes in UTF-8, so 300 plain characters), `label` (required, shown under it and read out). Always black on white; a text too long to draw is written out (the web draws up to 213 bytes, the limit of `qr.ts` in `ui`) |
| `kpi` | `label`, `value` (formatted), `hint?`, `tone?`, `onClick?` |
| `progress` | `value` 0–1, `label?` |
| `keyValue` | `items`: `[{ label, value }]` |
| `chart` | `kind` bar or line, `labels`, `series`: `[{ label, data }]`, `format` number, currency (`currency`) or percent |
| `funnel` | `steps`: `[{ label, value, note? }]` |
| `timeline` | `items`: `[{ title, subtitle?, done?, tone?, actionLabel?, onClick? }]` |
| `list` | `source { url, params }` answering `{ items, total, page, pageSize }`, `pageSize`, `empty`, `refreshOn`, `search { bind, placeholder }`, `filters [{ bind, label, options }]` |
| `textField` | `bind`, `label`, `errors` (signal), `field`, `multiline?`, `inputType?` text, number, date, email |
| `select` | `bind`, `label`, `options [{ value, label }]`, `errors`, `field` |
| `capture` | A picture taken here: `mode` photo or signature, `bind` (gets the upload's `{ id, name, mime, size }`), `label`, `url` (takes the form part `file`), `errors`, `field` |
| `button` | `label`, `variant` primary, secondary, text or danger, `onClick`, `busy?` (signal) |
| `tabs` | `bind`, `tabs [{ id, label }]`; panels use `visibleWhen: { signal, op: "eq", value }` |
| `chat` | `source { url }` answering `{ messages, canSend }`, `send { url, bind, busy }`, `refreshOn`, `placeholder` |
| `banner` | `text`, `tone` |
| `empty` | `title`, `text` |
| `divider`, `link` | `link`: `text`, `onClick` |

Tones: `neutral`, `accent`, `info`, `success`, `warning`, `error`.

A list item: `{ id, title, image?, subtitle?, meta?, badge? { text, tone }, progress?, trailing?, onClick? }`.

## Signals, templates and conditions

- **State signals** hold what the person typed or picked (`bind`), busy flags and field errors. Reloading the same
  screen keeps their current values.
- **Event signals** come from the server's long poll (`GET …/signals?after=<cursor>&wait=25` →
  `{ cursor, items: [{ name, data }] }`; the first call without `after` only returns the cursor) or an `emit` action.
  A screen's `on` handlers and a list's or chat's `refreshOn` react to them.
- **Templates**: in a request body, list params or a navigate route, `"$signal:name"` is the signal's value, `"$event"`
  the action's event (a request's answer) and `"$event.a.b"` a path inside it.
- **Conditions**: `{ signal, op, value }` with `op` truthy (default), falsy, eq, ne, in, empty, notEmpty; and `all`,
  `any`, `not`.

## Actions

`navigate { route }`, `back`, `reload`, `request { method, url, body?, busy?, errors?, into?, onSuccess?, onError? }`,
`emit { signal, value? }`, `set { signal, value }`, `toast { text, tone }`, `openUrl { url }`, `share { text, url }`,
`switchOrg { org }`, `confirm { title, text?, confirmLabel, then }`.

`share` opens the share sheet of the phone, or of the browser; a browser without one copies the text and the address. `url` is a
page anybody may open: `https`, or a path of the portal's own website (`/shop/acme/p/tea`), never `/api/…`; it and `text` may be
templates. An action type an app does not know is skipped, like an unknown component: a phone with an older version stays as it
is and does nothing on `share`, so a screen should not hang anything else on it.

A list stops at the first action that fails or a cancelled confirm. A request sets `busy` while it runs and ignores
repeat clicks; a 422 answer's `fields` go to the `errors` signal; another failure shows its `error` as a toast unless
`onError` is given. URLs must start with `/api/`.

## Words of the renderer

What the Kotlin renderer says by itself ("Load more", "Try again", what went wrong) is the enum `Phrase` in `sdui-core`, in
English. An app that speaks other languages gives `ScreenHost` a `Phrasebook`; every other text is the server's.

## In Rust

`ui::*` builds nodes. `form::Form` puts a phone form together: its fields, first values, error names, body and submit
button. The feature `testing` (dev-dependencies only) has `testing::submit(screen, label, typed)`, which answers the
request a button sends after the fields were typed in, so a portal's tests press buttons instead of repeating bodies.

## Tests

`cargo test -p dashapp-sdui`; `npx vitest run --root sdui/web` (from `core/platform`); in `mobile`,
`bash gradlew :sdui-core:jvmTest :sdui-compose:jvmTest`.

# Localization portal

The language of DashApp's screens, per organization, and the organization's own words ("Leads" becomes "Enquiries") (localization.dashapp.cloud). English is the source: it stays in the code, and shows wherever a translation is missing.

- `portal.json`: the glossary, the list of releases and the menu.
- `server/`: the `portal-localization` crate. The engine plus an extension for languages, texts, AI translation, the organization's wording and publishing.
- `web/`: the portal's pages (`web/src/`): Progress, Texts, Your wording and Languages. `web/public/texts.json` is written by `node ui/scripts/texts.mjs localization`.

## How it works

1. Every portal tells which English texts it shows when it starts: those of its `portal.json`, and those its web app and server mark for translation (`ui/README.md`, "Languages"). New texts arrive by themselves; nobody enters keys. The texts all portals share come with this server (`server/src/ui-texts.json`), and the options an organization adds to its lists come by event.
2. A text is its English words: the same words are translated once for every portal. A translation can read differently in one portal, module or field.
3. People write translations, import a file, or let AI write them (the organization's own model, from Integrations). All of them wait for review. Owners and admins approve.
4. Approved texts go to the portals as events: within 30 seconds by themselves, or when someone publishes. Each portal keeps the bundle of its own texts and serves it to its web app. No portal reads this database.

While a newer translation waits for review, people keep reading the approved one. When the English wording of a text changes, its translations are marked outdated and stay in use until someone checks them.

DashApp's own texts are reworded too. What organizations wrote for the old words moves to the new ones: their own wording stays, translations become outdated, and whoever never changed the text reads the new words (`server/src/revisions.rs`). The label or help of a field and the name of a menu are recognised by their place. When you reword another text in code (a page, a message, a list option, or the name and singular of a module at once), add `{ "was": "...", "now": "..." }` to `server/src/revisions.json`. A translation whose placeholders do not fit the new words is not moved.

## Rules

- A translation keeps every placeholder (`{{name}}`) of the English text and adds none. Plural forms are checked one by one; `other` is always needed, and a form for one number may leave out `{{count}}`.
- Translations are text. HTML is refused, and nothing here is ever drawn as HTML.
- Glossary: a word that is never translated, or always in the same way. AI keeps to it (a translation that breaks it is refused); people are warned.
- AI works in batches of 25 as a background job. A text it leaves out or gets wrong is listed in the job's failures.
- New texts can be translated by AI by themselves (Languages, "By itself"); the same set of missing texts is not tried twice, and the results still wait for review. Outdated ones are left to people.

## Routes (`/api/o/:org/l10n/...`)

| Route | What it does | Who |
| --- | --- | --- |
| `GET languages` | Languages with people and coverage, coverage per portal, settings, and the languages that can be added | members |
| `PUT languages` | Saves `{ languages, default, autoPublish, autoTranslate, portals, version }`; 409 when someone else was faster | owners, admins |
| `GET texts?language=&portal=&state=&kind=&q=&page=&pageSize=` | Texts with their translation; `state` is `missing`, `review`, `outdated` or `approved`. `language=en`: the organization's own wording | members |
| `GET texts/:id` | One text in every language, with its places and glossary words | members |
| `GET texts/:id/history?language=` | Who changed it, from what to what | members |
| `PUT texts/:id/:language` | Saves `{ value, place?, approve?, version? }`; answers `{ translation, warnings }` | members; `approve` owners, admins |
| `DELETE texts/:id/:language?place=` | Removes a translation | owners, admins |
| `POST texts/review` | Approves or sends back `{ language, ids \| allOf, approve }` | owners, admins |
| `POST translate` | Starts the AI job for `{ language, portal?, ids?, outdated? }` | members |
| `POST rename/preview`, `POST rename` | One word for another in every English text: `{ from, to, fromMany?, toMany?, portal?, ids? }` | members preview; owners, admins change |
| `GET export?format=csv\|json` | The texts of a search as a file | members |
| `POST import` | `{ language, rows, approve }`, 500 rows at a time; answers what was saved and why a row was refused | members; `approve` owners, admins |
| `POST publish` | Sends everything approved now | owners, admins |

## Events

| In | What it does |
| --- | --- |
| `*.screen-texts.snapshot` | The texts of a portal, with where each stands |
| `*.option-lists.updated` | The options an organization added to a list |
| `platform.snapshot.requested` | A portal starts: it gets the languages, the people's choices and its published texts again |

| Out | What it carries |
| --- | --- |
| `localization.text-requests.created` | Asks every portal for its texts (at start) |
| `localization.languages.snapshot` | The languages of an organization and the default |
| `localization.texts-<portal>.snapshot` | The approved texts of one portal in one language, with a version |
| `localization.people.snapshot` | The language each person chose, for a portal that starts |

## MCP tools

`list_languages`, `list_texts`, `get_text`, `preview_rename` read. `save_translation` and `translate_texts` write for review. `save_languages`, `review_translations`, `rename_word` and `publish_translations` are for owners and admins, and ask for a confirmation. The glossary and the releases have the engine's record tools.

## Tests

- Rust (`server/src/tests.rs`): languages, review and publishing, the rules of a translation, places, the organization's words, AI jobs (by hand and by themselves), files, reworded texts, snapshots for a portal that starts, and the MCP tools, each with permissions and bad input.
- Web: every page and dialog, and the file reader.

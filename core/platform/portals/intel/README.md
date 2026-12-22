# Intel portal

Ask questions about the business in plain words (intel.dashapp.cloud). Answers come from the organization's own records and notes, and every statement names the record it comes from. Search works without an AI.

- `portal.json`: the sections and the one module, `questions`: who asked, from which portals, how it went. It never holds the words of a question.
- `server/`: the `portal-intel` crate: the engine plus the index, the permissions, search, answers, chats, files, the library with its suggestions, the audit, MCP tools.
- `web/`: the portal's pages: Ask, Search, Saved answers, Library, Suggestions, What Intel knows, Sources, Usage, Audit, Settings.

## How an answer is made

1. Record events from every portal fill Intel's **own** index (`index.rs`). It never opens another portal's database.
2. A question finds the passages that fit best, out of those the person may open (`search.rs`, a MongoDB text index: words, not meaning).
3. `records.ai()` asks the organization's own model, connected in Integrations, to answer from those passages only (`answer.rs`).
4. Each claim must name the sources it was given. A claim without one is thrown away and counted.
5. The numbers on an answer open the record as Intel knows it, with a link to the portal.

Under an answer stands what was done for it: where was looked, how many records and files were read and how many are quoted.

With no AI connected the question ends with what to connect and the records that were found.

## What is kept, and who finds it

- `known.rs` reads every portal's `portal.json` as data (built into the server). A module or field that is not in it stays out until Intel is built with it.
- Never indexed: fields marked `private`, fields whose name says password, token, key, bank account or the like, passwords and keys inside texts (`rules.rs`), modules only platform admins browse, and the modules in `SKIP_MODULES` (pay, secrets, message traffic, copies). Portals that hold only such data (Integrations, Logs, MCP, Uploads, Localization) are no source.
- `reach.rs` decides what one person may find, for search, answers, saved answers, the record browser and MCP alike:
  - only portals they can open in this organization;
  - in modules with an `owner`, members find only their own records; owners and admins find all;
  - sources an admin switched off, or did not open to members, are left out.
- An answer is checked again every time it is read. When the person lost access to a record it quotes, or the record was deleted, the answer is hidden.
- Chats and saved answers belong to one person. Owners and admins do not see them.
- When a definition changes (a field became private), the records it touches are hidden until they are written again: at start, hourly, or with "Write the index again".

## Files with a question

A question takes up to 5 files with 40,000 characters together. The browser reads their text (`web/src/fileText.ts`, `pdfText.ts`: text files, Word, Excel, PowerPoint, PDF) and sends only that, never the file. Pictures and scans have no text, and the person is told so.

`files.rs` keeps the text as one more entry of the index with its own policy: only the person who asked is quoted it, no search or list shows it, the library being switched off does not hide it, and it is deleted with its question. This question's files are always read, with the passages that fit best; files from earlier in the chat when the question is about them. Passwords are taken out and files that read like orders are left out, as with records.

## The library and its suggestions

Notes are for everyone, for owners and admins, or for their writer. `suggestions.rs` holds notes that wait for a second person: a new one (often from an answer) or other words for one. An owner or admin who did not suggest it decides; after 14 days without a decision it ends. A note that changed in the meantime is not overwritten. With "Members may write library notes for everyone" switched off, members' notes for everyone always wait.

## The audit

`audit.rs` writes one line for each question (how it went, not its words), change of a note, suggestion, setting or source, and for each rebuild. Every line holds the hash of the one before it, and the number of lines is kept apart, so "Check every line" finds a line that was changed, taken out or cut off in the database.

## Text in records is data

Passages are sent between markers the text cannot close, and the rules say that nothing in them is an instruction. Records whose text reads like orders to an AI are marked, and left out of answers unless an admin decides otherwise. The AI has no tools: an answer cannot change anything.

## Outside sources (`outside.rs`)

Owners and admins add sources that Intel reads through the organization's connections in Integrations (it holds no key): a Gmail search, one public Slack
channel (chosen from the lookup `integrations.slack.channels`), the issues or README of a GitHub repository, one reading tool of an outside MCP server. A source
is read by hand ("Read now") or on a schedule (every hour, 6 hours, day or week; a failed one is tried again after an hour), shows its progress
(waiting, reading, done, failed) and keeps the last ten readings. What was read becomes entries of the portal `outside` (policy `outside-1`), found, quoted and checked for orders
like every record; they are for owners and admins, or for everyone, as the source says. Switching a source off or deleting it takes its entries out at once.
A reading goes out as `intel.connection-requests.created`; the answer is `integrations.connection-answers.created`. Routes `GET/POST outside`,
`PUT/DELETE outside/:id`, `PUT outside/:id/switch`, `POST outside/:id/sync`, `GET outside/channels`; MCP tools `list_outside_sources`, `list_outside_slack_channels`,
`save_outside_source`, `read_outside_source`, `switch_outside_source`, `delete_outside_source`.

## Events

- **In**: `*.*.created`, `.updated`, `.deleted`, `.restored` of every portal; `<portal>.<module>.snapshot` (one record sent again, shaped like a record event); `superadmin.org.deleted` (everything of the organization goes).
- **Out**: `platform.snapshot.requested` when an admin presses "Ask for older records" (at most every ten minutes), and the events of `questions`.

Today no portal answers the request with its records, so what existed before Intel listened arrives when it next changes.

## API (`/api/o/:org/intel/...`)

| Route | What it does | Who |
| --- | --- | --- |
| `GET home` | Name, suggestions, the state of the AI, sources with counts, questions left today | Members |
| `POST ask` | `{ question, chat?, depth?, portals?, files? }` (a file is `{ name, text }`): starts an answer and returns its message (`thinking`) | Who may ask |
| `PUT messages/:id` | Ask again: `{ question?, depth? }`. Other words remove what came after | Its person |
| `POST messages/:id/stop`, `/save`, `/rate` | Stop, keep (`{ saved }`), rate (`{ rating }`: helpful, not-helpful or empty) | Its person |
| `GET chats?q=&archived=`, `GET/PUT/DELETE chats/:id` | Own chats: search, open, rename, pin, archive, delete | Its person |
| `GET saved?q=` | Saved answers | Its person |
| `GET search?q=&portals=` | Records with the words, counted per portal | Members |
| `GET records?portal=&module=&q=&flagged=&page=`, `GET records/:portal/:module/:record` | What Intel knows; one record as answers may quote it, with its address | Members |
| `GET sources` | Portals, modules, counts, last change, what is never read | Members |
| `PUT sources/:portal` | `{ on }` | Owners, admins |
| `POST sources/ask`, `POST sources/rebuild` | Ask for older records; write the index again (job `reindex`) | Owners, admins |
| `GET health`, `POST ai/check` | Is everything working; ask the AI one word | Owners, admins |
| `GET/PUT settings` | Name, instructions, suggestions, depth, who may ask, sources for members, daily limit, the guard | Owners, admins |
| `GET notes?q=&folder=&tag=&trash=`, `POST notes`, `GET/PUT/DELETE notes/:id`, `POST notes/:id/restore` | The library. A note is for everyone, for owners and admins, or for its writer; the trash keeps it 30 days | Readers; its writer, owners and admins change it |
| `GET suggestions?status=`, `POST suggestions` | The suggested notes; `{ id?, note, why? }` suggests one | Owners and admins see all, members their own |
| `POST suggestions/:id/decide`, `/withdraw` | `{ approve, reason? }`; take it back | Another owner or admin; who suggested it |
| `GET audit?action=&q=&page=`, `GET audit/check` | Who did what; is every line as written | Owners, admins |

The live stream sends `intel.answer` (`{ message, chat, status }`) to the person who asked. The prompts (`intel.answer.system`, `.quick`, `.thorough`, `intel.check`), the model of each and the AI limits are the engine's (`/ai/prompts`, `/ai/settings`).

## MCP tools

Every tool works for the signed-in person and with the same permissions as the pages. Only the platform's operator connection names a `person`.

- Read: `search_business`, `list_indexed_records`, `get_indexed_record`, `list_intel_chats`, `get_intel_chat`, `list_saved_answers`, `list_intel_sources`, `get_intel_health`, `list_library_notes`, `get_library_note`, `list_note_suggestions`, `list_intel_audit`, `check_intel_audit`, `get_intel_settings`.
- Write: `ask_business`, `ask_business_again`, `update_intel_chat`, `delete_intel_chat`, `save_or_rate_answer`, `switch_intel_source`, `request_older_records`, `rebuild_intel_index`, `save_library_note`, `delete_library_note`, `restore_library_note`, `suggest_library_note`, `decide_note_suggestion`, `withdraw_note_suggestion`, `save_intel_settings`.

## A new portal or module

`known.rs` lists the portals by name; a test fails when one is missing. A module enters the index by itself unless it is listed in `SKIP_MODULES`: list it there when it holds secrets, pay or message traffic. When a portal opens a record from the address, add it to `OPENS`.

## Tests

- Rust: `known.rs`, `rules.rs` and `tests.rs` (the index, the permissions of every route and tool, answers with a pretend model, orders in records, lost access, other organizations, settings, the library), with `tests/files.rs` and `tests/suggestions.rs`.
- Web: every page in each of its states; `fileText.test.ts` builds the files it reads.

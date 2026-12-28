# Uploads portal

Every file of an organization in one place (uploads.dashapp.cloud).

Two kinds of files are listed together:

1. **The library**: files uploaded here, kept by this portal, with folders, older versions, a trash and a history.
2. **The other portals' files**: a list built from their file events. They stay where they are and are read only here; opening one goes to its portal. Files in fields marked `private: true` are never announced, so they never show.

- `portal.json`: upload rules (one record per place: portals, mobile app, website and upload links) and crop presets. Both are `"writes": "extension"`.
- `server/`: the `portal-uploads` crate, the engine plus this portal's extension.
- `web/`: the pages (`web/src/custom.tsx`) and the public page behind an upload link (`PublicUpload.tsx`, at `/s/<token>`).

## Pages

| Page | What it does |
| --- | --- |
| Storage | Files and space per portal, type, person and how they came, growth, largest files, the space limit, and "Sync files" (asks the portals for their files again). |
| Files | Folders, the other portals with their lists ("CRM / Sales orders"), a table and a picture view, search and filters (type, portal, size, who can see it, how it came, person, dates), bulk move, share and delete. A file opens with its preview, where it is used, copies, older versions and history; it can be renamed, moved, shared, replaced, edited or deleted. |
| Upload | Many files at once with progress, folder and visibility; one that failed goes on from where it stopped. Pictures are made smaller first as the rules say, and can be cropped right after. Import from a public https link. |
| Upload links | Links for people outside: what may be sent, how many files, how large, how long, when the last file came and which files they are. The link is shown once. |
| Trash | Restore, or (admins) delete for good. |
| Organizer | Owners and admins file the library's loose files into folders by a rule (kind, month, kind and month, or who uploaded them), for files in no folder or for every file, up to 1000 a run. A run is a preview first (nothing moves), then applied; files moved by someone since the preview are left alone. An applied run can be rolled back: files go to the folder they came from and the folders the run made are removed when empty. |
| Upload rules, Crop presets | Settings (admins change them, everyone reads them). |

The picture tools (turn, crop, resize, convert, compress) run in the browser and save a new version or a copy.

## Public files

A public file has an unguessable address (`/api/f/<key>`) that ends: after 30 days, or 1 to 365 as asked (`publicDays`, again at any time to renew it). When it ends the file goes back to the team. `newAddress` replaces the address and the old one stops at once, as it does when the file is no longer public. The file says how often the address was opened. Files that were public before addresses ended got 365 days.

Whatever people upload is never run: every answer with a file's bytes has its own strict content policy (sandboxed, except a PDF, which browsers only show outside a sandbox) and `nosniff`.

## Who sees what

Owners and admins see everything. A member sees the library's team and public files, their own private ones, and the other portals' files they uploaded themselves. Members change only their own library files and folders. Every route and tool checks this on the server.

## How files are stored

The bytes are in this portal's own collection (`file_chunks`, parts of 240 KB), not in the engine's file store. That store gives any member any file by its id, removes files no record holds, keeps at most 25 MB a file and cannot count downloads or keep versions. The most an organization may allow is 50 MB for a picture or document, 100 MB for audio and 200 MB for a video or archive. An upload nobody finishes is forgotten after a day; until then it counts against the space limit, so many uploads at once cannot go past it.

The type of a file is read from its bytes, not from its name. The rules of `portals` hold for signed-in uploads and imports, those of `website` for upload links.

## Copies in Google Drive

The library is kept on the platform's own server (this portal's database). With `driveCopies` on in the rules of `portals` (off at first), every file of the library also gets a copy in the organization's Google Drive (`server/src/drive.rs`): every two minutes the files whose newest version is not there yet, oldest first, 10 per organization, those from before it was switched on too. Private files are never copied, and what is renamed or deleted here stays in the Drive as it was.

This portal has no key: it asks Integrations (`drive.store`), which reads the file at `GET /api/drive-copies/:pass` and puts it in the connection's folder, under Images, Videos, Audio, Documents or Archives. A pass is random, opens one version of one file, and ends with the copy, after 15 minutes at the latest. A copy that fails is tried again after 10 minutes, then twice as long each time, a day at most; the file's details say why.

## Addresses for posts

A social network fetches the picture or video of a post itself, without signing in. When a post with a file of the library goes out, Marketing asks `POST /api/internal/posting-address/:org` `{ url }` (inside the platform only, with `INTERNAL_TOKEN`) and gets `/api/posted-files/:pass/:name` (`server/src/posting.rs`): random, for that one file, for a week, ending like the file. The file itself stays as it is; private files get no address.

## API (`/api/o/:org/library/...`)

| Route | What it does |
| --- | --- |
| `GET files` | One page: `view` (live, trash), `q`, `folder` (id or `top`), `kind`, `portal`, `module` (a list of another portal, or `none`), `source` (`upload`, `import`, `link`, `edit`, `portal`), `link` (an upload link's id), `person`, `visibility`, `minSize`, `maxSize`, `from`, `to`, `sort`, `dir`, `page`, `pageSize`. |
| `GET`, `PUT files/:id` | A file with its versions, copies and history; change its name, folder, visibility, note, or public address (`publicDays`, `newAddress`). |
| `GET files/:id/content?v=&download=1&open=1` | Its bytes (ranges work). A download is counted and kept in the history; `open=1` notes there who looked, once a day. |
| `POST files/:id/delete`, `restore`, `purge`, `versions/:n/restore` | The trash and older versions. `delete` and `purge` need a `reason`; `purge` is for admins. |
| `POST bulk` | `move`, `share`, `delete`, `restore` or `purge` for up to 200 files (`share` takes `days` for a public address). |
| `GET`, `POST folders`, `PUT`, `DELETE folders/:id` | Folders, and the other portals with their lists (`portals`). Deleting a folder moves what is in it one level up. |
| `POST uploads`, `GET uploads/:id`, `PUT uploads/:id/parts/:n`, `POST uploads/:id/finish`, `DELETE uploads/:id` | An upload in parts; a part may be sent again, and `GET` says which are `missing`. `replace` gives a file new bytes. |
| `POST import` | Fetches a public https link. Only public addresses, no redirects. |
| `GET`, `POST links`, `POST links/:id/revoke` | Upload links. |
| `GET storage?days=` | The storage figures (7, 30, 90 or 365 days). |
| `GET rules`, `PUT rules/:surface`, `POST presets`, `PUT`, `DELETE presets/:id` | Rules and crop presets (changes: admins). |
| `POST sync` | Asks one portal, or all, to announce their files again (admins). |
| `GET`, `POST organizer` | Admins. The runs with their counts and the ways to organize; plan a run (`rule`, `scope`, `dryRun`, default true: a preview). |
| `GET organizer/:id?page=&pageSize=&status=` | One run with a page of its files (was in, goes to, state, why not). |
| `POST organizer/:id/apply`, `rollback` | Moves what a preview planned; puts an applied run back. |

The platform's own services (the reel renderer) start, send and finish uploads and read a file's content as the person they work for:
`Authorization: Bearer <INTERNAL_TOKEN>` with `x-internal-service` and `x-internal-actor`. They get exactly that person's access here
(`portal_engine::internal`), and a wrong token is refused.

Without a session: `GET /api/t/:token` (an upload link's page), `POST /api/u/start` and `/api/u/:id/...` (sending through it, with the key the start gave in `x-upload-key`), `GET /api/f/:key` (a public file), `GET /api/drive-copies/:pass` (a file while it is copied to the Drive), `GET /api/posted-files/:pass/:name` (a file of a post).

## Events

Out:

- `uploads.files.created`, `.updated`, `.deleted`: the library's files, in the same shape as every portal's. Private files are not told.
- `uploads.upload-rules.created`, `.updated` and `uploads.crop-presets.*`: follow these to hold uploads elsewhere to the same rules. `values.surface` says which place they are for.
- `uploads.connection-requests.created`: asks Integrations to copy a file to the Drive.
- `uploads.sync-requests.created` with `{ portal? }`: once per organization at first start, and from "Sync files".

In:

- `*.files.created`, `.updated`, `.deleted` of every other portal. The same file may be told more than once: it is kept by portal and file id, and an older event never replaces a newer one.
- `integrations.connection-answers.created`: how a copy to the Drive went.
- `superadmin.org.upserted`: a new organization gets its first rules, crop presets and sync.

## MCP tools

- Read: `list_files`, `get_file`, `read_file` (up to 4 MB), `list_folders`, `storage_report`, `list_upload_links`, `get_upload_rules`, `list_organizer_runs`, `get_organizer_run`.
- Write: `upload_file`, `import_file_from_link`, `change_file`, `restore_file_version`, `restore_files`, `create_folder`, `change_folder`, `create_upload_link`, `stop_upload_link`, `save_crop_preset`, `sync_files`, `organize_files` (only plans).
- Write, asked again first: `apply_organizer_run`, `rollback_organizer_run`, `delete_files`, `delete_files_for_good`, `delete_folder`, `save_upload_rules`, `delete_crop_preset`.

## Tests

- Rust (`server/src/tests.rs` and beside the code): uploads in parts, the rules, versions, trash, folders, access, links, the import guard, public addresses that end, the space limit, the list from events, figures and tools.
- Web (`web/src/*.test.tsx`): every page and state, sending in parts with retries and going on after a failure, and the picture tools' geometry.

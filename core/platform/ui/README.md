# @dashapp/platform-ui

The shared React (MUI) library every portal's `web/` app is built from: the portal shell (`PortalApp`), the generic
module pages, and the building blocks below. A portal imports everything from `@dashapp/platform-ui`; test helpers
come from `@dashapp/platform-ui/testing`.

```sh
npm test            # vitest + Testing Library (jsdom)
npm run typecheck   # tsc --noEmit
npm run build       # vite library build of src/index.ts into dist/ (dependencies stay external)
node ../scripts/coverage.mjs ui   # the CI gate: 100% lines, statements, functions and branches
```

## The shell

`<PortalApp definition={definition} custom={{ leads: LeadsPage }} />` loads the session and routes
`/`, `/o/:org`, `/o/:org/:section` and everything under a section (`/o/:org/:section/*`), so a custom section owns its
own detail pages and tabs (`/o/acme/leads/l42?tab=notes`). The first Tab stop of every page is "Skip to content". It mounts a `ConfirmProvider` and a `ToastHost` once, so
`useConfirm()` and `notify()` work on every page.

A file field with several photos shows a "Photo gallery" button beside its chips (`FileChips`, `Gallery`): the photos large, one at a time, with arrows and a row of small ones; not while the files are being edited.

The frame also brings, without any code in a portal: the portal's background jobs in the header (`HeaderJobs`: a ring with
the progress while one runs, Cancel, Retry, and Undo after deleting many records); guided tours (below); and, for owners
and admins, "Who may do what" in the account menu (`AccessDrawer`: a member only reads, or opens only some pages). With
`limits` on the session's organization the menu shows only the pages someone may open, every module is shown read-only to
someone who only reads, and the header says "Read only". The server refuses the rest whatever a page shows. While platform
admins keep the portal closed (`core/platform/README.md`, "Portals that are closed"), any answer 503 with `closed` puts the
message on the whole screen with "Try again"; what was typed under it stays. Platform admins work on with a line above every page
(`src/shell/Closed.tsx`). `renderPage(ui)` from `/testing` does the same in tests.

An organization's brand (colours, logo, tab icon, name, links) is applied by the shell (`src/brand`, `core/platform/README.md`
"An organization's brand"). Pages take colours from `tokens` in `sx` and from `paletteOf(theme)` where a concrete colour is
needed, never from `palettes[mode]`, so they follow it.

Next to light and dark, the header's theme menu (`ThemeToggle`) and "Settings" in the account menu (`SettingsDrawer`, with a
small picture of each) offer colour themes: DashApp, Ocean, Forest, Violet, Amber
and Graphite (`COLOR_THEMES` in `src/brand/colorThemes.ts`, the phone app's), and "Brand colours" where the organization has
its own. A person's choice wins over the brand; until they choose, the brand's colours show, else DashApp's. It is kept like
the density: `localStorage.dashapp_colors` and the cookie of the same name on `.dashapp.cloud`, read before the first paint
of the app. `themePalette(theme, mode)` makes the colours readable in both modes, and `tokens` and `paletteOf` hold them.

The overview is the same in every portal: a tile opens the list it counts (`f.<field>=<value>` in a list's address are the
filters it opens with, also for `ModuleDataTable`), and "Arrange" lets each person choose and order the tiles and charts for
themselves. "TV view" and "Share" show it on a TV or behind a link (`core/platform/README.md`, "Boards"); `/tv/:org/:board`
and `/shared/:token` are pages of `PortalApp`.

The header's global search (`src/search`: `GlobalSearch`, `SearchPage`, `RecordOpener`) searches every portal of the organization and answers
questions with the AI; see `core/platform/README.md`, "Global search". `Header` takes the `sections` it offers before anything is typed.

## Building blocks

Every block is generic (no CRM words in it) and is used by passing data and callbacks. Blocks that talk to the engine
say so; the routes are in "Engine contract" below.

### Feedback

| Block | Import | Use |
| --- | --- | --- |
| Confirm dialog | `ConfirmProvider, useConfirm, useConfirmOrNative` | `if (await confirm({ title: 'Delete Asha?', destructive: true, confirmLabel: 'Delete' })) …` (`useConfirmOrNative` falls back to `window.confirm` outside a provider) |
| Toasts | `notify, notifySuccess, notifyError, notifyWarning, useNotify, ToastHost` | `notify('Saved', { action: { label: 'Undo', onClick: undo } })`; toasts queue and show one at a time |
| Bell of the header | `NoticeBell, noticesChanged, useNoticesChanged` | `custom = { …pages, header: Bell }` puts a portal's own component in the header of every page; `Bell` returns `<NoticeBell path={…} read={(answer) => ({ items, unread })} onSeen={(answer) => markAll()} onOpen={(n) => markOne(n.id)} page="/o/acme/alerts" />`. It shows how many are new, opens a panel with the latest eight, and looks again every minute. The portal's page of notices calls `noticesChanged()` after marking some as read and `useNoticesChanged(reload)`, so both stay the same |
| Error reports | `PortalApp errorsTo` | `<PortalApp definition={…} custom={…} errorsTo="own-errors" />`: a crashed panel and errors nobody caught go to `POST /api/o/:org/own-errors` `{ errors: [{ name, message, stack, component, page }] }` with the signed-in session; each once, ten a page at most, without emails, long numbers, ids or queries. Left out, they go to the engine's `screen-errors`, and from there to the Logs portal (`src/feedback/errorReports.ts`) |
| Use of DashApp | `PortalApp usageTo` | Every portal tells how its pages are used (`src/feedback/usage.ts`): pages opened, clicks with the words of the element, scrolling, the pointer every quarter second and, once a second, the boxes of the page. Sent every ten seconds and when the page hides to `POST /api/o/:org/usage` (`usageTo`, default `usage`). A field is named by its label or placeholder, never its value; emails and long numbers are masked; an element marked `data-private` shows as dots. Analytics counts it and, where owners switch replays on, plays visits back |
| Polling | `usePolling` | `usePolling(reload, { intervalMs: 5000, enabled: running })`: pauses while the tab is hidden |

### Data table

| Block | Import | Use |
| --- | --- | --- |
| Data table | `DataTable` | `<DataTable tableId="crm-leads" ariaLabel="Leads" columns={columns} rows={rows} getRowId={(r) => r.id} />`, or `fetchRows={(query, signal) => …}` for server paging. Search, column filters (text, number, date, enum, yes/no), sorting, column chooser, compact rows, saved views per person (default on), row tick / Shift-range / select all matching, bulk actions with confirm, CSV and Excel export |
| Module table | `ModuleDataTable, moduleColumns, moduleListQuery, useModuleRows` | `<ModuleDataTable module={module} tableId="crm-deals" onRowClick={open} />`: a `DataTable` over a portal module's engine list |
| Table helpers | `queryRows, matchesFilter, describeFilter, toCsv, toXlsx, downloadBlob, isViewState, …` | the table's pure logic, for tests and custom tables |

Saved views keep `{ search, sort, filters, hidden, pageSize }` per person through the engine. A view marked "Open by
default" opens with the table. A view saved by an older release has its missing parts filled from the defaults, and
filters on columns that are gone are dropped. `tableId` follows the engine's id rule: `a-z 0-9 . _ -`, at most 80
characters.

### Layout

| Block | Import | Use |
| --- | --- | --- |
| URL tabs | `UrlTabs, useTabParam` | `<UrlTabs items={[{ value: 'overview', label: 'Overview' }, { value: 'notes', label: 'Notes', count: 3 }]} fallback="overview">{(tab) => …}</UrlTabs>`: the tab lives in `?tab=`, so reloads and links keep it |
| Detail page | `DetailPage, DetailHero, StatTile, ActionButton, initials` | `<DetailPage backTo="/o/acme/leads" hero={<DetailHero title="Asha Rao" chips={…} actions={…} stats={…} />} tabs={tabs} renderTab={(tab) => …} side={…} loading={loading} error={error} onRetry={reload} />` |
| Drawers | `DetailDrawer, ShiftingDrawer, PanelSection, PanelBoundary` | `<DetailDrawer open onClose={close} title="Activity">…</DetailDrawer>`; `ShiftingDrawer` pushes the page aside and has a second `panel` |
| Floating window | `FloatingWindow, useFloatingFrame, clampRect, initialRect` | `<FloatingWindow title="Call" onClose={end}>…</FloatingWindow>`: draggable, resizable, minimise and full screen, kept inside the window |

| Scrolling box | `ScrollBox` | `<ScrollBox label="Variants"><Table>…</Table></ScrollBox>`: put every wide table in one. It scrolls sideways instead of the page, and the keyboard can scroll it |
| Row that opens | `OpenRow` | `<OpenRow onOpen={() => open(row.id)}>…cells…</OpenRow>` in a `TableBody`: opens by click and by Enter. Never put `onClick` on a plain `TableRow` |

**Sizes.** The theme gives controls, text and cards their size for the person's density (Comfortable or Compact) and for
touch. Do not set heights, paddings or font sizes on buttons, fields, chips and tables; Comfortable text is never below 13 px. Between
the parts of a page use `tokens.section`, inside cards the theme's spacing (`p: 2` is 16 px on a phone, 24 px on a desktop).

### Forms

Every form is React Hook Form with a Yup schema: `useSchemaForm(schema, { defaultValues, onSubmit })`. It checks a field
when a person leaves it, from then on with every change, and all of them on submit, which focuses the first wrong one.
Messages stand under their fields. `onSubmit` gets what the schema made of the values (trimmed, numbers as numbers).
When it throws, an `ApiError` puts its `fields` at the fields; any other message is one line under the form. Nothing is
sent twice.

```tsx
import { FormDialog, FormMoney, FormNumber, FormRows, FormSelect, FormText, orgApi, request, rules, useSchemaForm, y } from '@dashapp/platform-ui';

const TEAM = y.object({
  name: rules.text(80).required('Name the team.'),
  lead: rules.email().required('Say who leads it.'),
  kind: y.string().oneOf(['sales', 'support']).required(),
  seats: rules.whole(1, 50),
  budget: rules.money().when('kind', ([kind], budget) => (kind === 'sales' ? budget.required('Sales teams need a budget.') : budget)),
  links: y.array().of(y.object({ url: rules.url().required('Paste a link.') })).max(5),
});

function NewTeam({ org, onClose, onSaved }: Readonly<{ org: string; onClose: () => void; onSaved: () => void }>) {
  const form = useSchemaForm(TEAM, {
    defaultValues: { name: '', lead: '', kind: 'support', seats: '5', budget: '', links: [{ url: '' }] },
    onSubmit: async (team) => {
      await request(`${orgApi(org)}/teams`, { method: 'POST', body: team });
      onSaved();
    },
  });
  return (
    <FormDialog title="New team" submitLabel="Create" form={form} onClose={onClose}>
      <FormText name="name" label="Name" required autoFocus />
      <FormText name="lead" type="email" label="Lead" hint="Their work email." required />
      <FormSelect name="kind" label="Kind" options={[{ value: 'sales', label: 'Sales' }, { value: 'support', label: 'Support' }]} />
      <FormNumber name="seats" label="Seats" required />
      {form.watch('kind') === 'sales' && <FormMoney name="budget" label="Budget" required />}
      <FormRows name="links" label="Link" newRow={() => ({ url: '' })} max={5}>
        {(nameOf) => <FormText name={nameOf('url')} label="Address" />}
      </FormRows>
    </FormDialog>
  );
}
```

| Block | Import | Use |
| --- | --- | --- |
| The form | `useSchemaForm` | All of React Hook Form (`watch`, `setValue`, `reset`, `control`) and `submit`, `errors` (by path: `links.0.url`), `problem`, `busy`, `changed`. A page with its own buttons calls `form.submit()` |
| Around it | `FormDialog, SectionedForm, Wizard, Form, FormSubmit` | `form={form}` on any of them; `Form` is the plain one for a page, with `<FormSubmit>Save</FormSubmit>` inside. Sections and steps name their `fields`, so a wrong one opens |
| Fields | `FormText, FormNumber, FormMoney, FormPassword, FormSelect, FormAutocomplete, FormTags, FormCheckbox, FormCheckboxes, FormSwitch, FormRadio, FormDate, FormDateTime, FormTime, FormPhone, FormColor, FormStaff, FormFile, FormRecordInput` | Each takes `name`, `label`, `hint`, `required` (the mark; the schema decides) and shows its message under itself. `FormText` takes what MUI's `TextField` takes |
| Any other input | `FormField, useFormField` | `<FormField<string> name="body">{({ value, onChange, onBlur, inputRef, error }) => …}</FormField>` |
| Rows | `FormRows` | A list in the form: add, remove, `reorderable`, `min`, `max`, `rowTitle`; `nameOf('email')` names a field of the row |
| Dates and times | `DatePickerLayer` | `PortalApp` mounts it: a press on any date, date-and-time, time or month input opens the MUI calendar or clock instead of the browser's. The input and its value stay as they are, so a page does nothing for it |
| Schemas | `y, rules` | Yup with plain messages, and what many forms share: `rules.text, textOrNull, email, phone, url, day, whole, money`. A message is a plain string (it goes through `t()`), or a function when it has values in it |
| A module's fields | `recordSchema` | The schema the generic record form uses: the server's rules for each field type |

Yup has a few traps:

- Form values are text. `y.number()` of this package reads `''` as nothing, so `required()` says your message; with plain Yup it is "must be a number". An optional number is then undefined, which JSON leaves out: to clear a saved one use `.nullable().default(null)`.
- `y.string()` without `required()` lets `''` and undefined through, but `min(3)` refuses `''`. For "empty or at least 3" use `rules.text().test(…)`. `matches()` needs `excludeEmptyString: true`.
- Write `required()` before the other checks: of several messages for one field the first is shown.
- `trim()` changes the value only for `onSubmit`; the input keeps what was typed.
- `when('kind', ([kind], schema) => …)` gets a list and has to return a schema in every case. A field that is not on the screen is still checked; its message then shows in the line under the form, so make it depend on `when` too.
- Keys the schema does not name are dropped. `oneOf` does not let `''` through: add it (`oneOf(['', …])`) for an optional choice.
- In a test, `checkForm(schema, values)` from `/testing` gives `{ value, errors }` without drawing the form.
- Schemas are made when a file loads, before the language is known: never `t('…')` in a schema, only `() => t('…', { n })`.

These go without a schema, or keep their own:

| Block | Import | Use |
| --- | --- | --- |
| Sectioned form | `SectionedForm, sectionErrorCount, coversKey` | `<SectionedForm form={form} sections={[{ id: 'basics', title: 'Basics', fields: ['name'], content: … }]} />`: an error summary that focuses the field, error counts per section, Save and Save & Continue (`onSubmit(values, intent)`) |
| Repeating rows | `RepeatingRows, validateRows, duplicateRowErrors, rowErrorsOf` | `<RepeatingRows label="Contacts" prefix="contacts" rows={rows} onChange={setRows} newRow={() => ({ name: '' })} renderRow={(row, h) => …} reorderable />` for a list a page keeps itself |
| Phone | `PhoneInput, splitPhone, joinPhone, phoneKey, COUNTRY_DIALS` | `<PhoneInput label="Phone" value={number} dial={dial} onChange={(number, dial) => …} />` |
| Staff picker | `StaffPicker` | `<StaffPicker label="Owner" value={ownerEmail} onChange={(m) => setOwner(m?.email ?? null)} />`: searches the staff directory and shows "(removed)" for someone no longer in the organization |
| Filter builder | `FilterBuilder, useLiveCount, emptyFilter, cleanFilter, describeFilterTree, …` | `<FilterBuilder fields={fields} value={tree} onChange={setTree} count={(tree, signal) => countMatches(tree, signal)} />`: AND rules plus OR groups, with a live match count |
| Theme inputs | `ColorField, SliderField, HEX_COLOR` | `<ColorField label="Brand colour" value={hex} onChange={setHex} />`, `<SliderField label="Corners" value={8} min={0} max={24} onChange={…} />` |

### Editors

| Block | Import | Use |
| --- | --- | --- |
| Rich text | `RichTextEditor, RichTextView, sanitizeHtml, mentionsOf, plainTextOf` | `<RichTextEditor label="Note" value={html} onChange={setHtml} mentions={(q, signal) => searchStaff(org, q, { signal }).then(toItems)} />` (tiptap, loaded lazily; `@` mentions); `<RichTextView html={html} />` shows saved HTML, sanitised |
| Code | `CodeEditor, formatJson, formatMarkup` | `<CodeEditor label="Template" language="html" value={code} onChange={setCode} />` (CodeMirror, loaded lazily; html, mjml, json, text) |
| HTML preview | `HtmlPreview, previewDocument, PREVIEW_WIDTHS` | `<HtmlPreview html={rendered} />`: a sandboxed iframe (no scripts) at desktop or phone width |

### Dashboards and charts

| Block | Import | Use |
| --- | --- | --- |
| Read-mostly list | `LogView, LogDetail, CodeBlock` | `<LogView module={m} tabs={{ field: 'status' }} onOpen={open} rowActions={(r) => <Button aria-label={`Edit ${r.values.title}`}>Edit</Button>} />`: search, tabs, filters, pages and a side panel; `rowActions` puts buttons at the end of each row that never open it |
| Download button | `DownloadButton, requestFile` | `<DownloadButton path={orgApi(org.slug) + '/papers/p1/pdf'} fileName="paper.pdf">Download PDF</DownloadButton>`: a file the server makes; when it refuses, its reason is a message and not a page of JSON |
| QR code | `QrCode, qrSvg` | `<QrCode text={product.sku} size={84} />` draws a text of up to 213 characters in the page (nothing when it is longer); `qrSvg(address)` is the same as a picture to download. Made in the browser: no text goes to another service |
| Dashboard grid | `DashboardGrid, isLayout, resolveLayout, downloadPng` | `<DashboardGrid dashboardId="crm-home" widgets={[{ id: 'leads', title: 'Leads', w: 6, h: 3, render: () => <LeadsChart /> }]} />`: Customise lets a person drag (handle or arrow keys) and resize widgets, then save the layout per person; export as PNG |
| A board of the extension | `BoardPage, BoardActions` | `<BoardPage id="live" title={title} description="Who is here now." />`: its numbers and charts, kept fresh, with "TV view" and "Share"; `BoardActions` is only the buttons |
| Funnel | `FunnelChart, funnelRows` | `<FunnelChart title="Lead funnel" stages={[{ key: 'new', label: 'New', count: 120 }, …]} phases={[{ label: 'Qualify', from: 'new', to: 'contacted' }]} onStageClick={…} />` |
| Doughnut / polar | `PartsChart, partsSummary` | `<PartsChart title="By source" parts={[{ label: 'Web', value: 42 }]} kind="doughnut" />` (`kind="polar"` for a polar area); a text summary for screen readers |
| Score ring | `ScoreRing, ScoreQuickView, scoreBand` | `<ScoreRing score={72} />`; `<ScoreQuickView score={72} classification="Warm" factors={[{ label: 'Has email', points: 10, max: 10 }]} />` opens the breakdown on click |

### Calendar, surveys, media, email, jobs

| Block | Import | Use |
| --- | --- | --- |
| Calendar | `EventCalendar, EventDrawer, dueUrgency` | `<EventCalendar events={[{ id: 't1', title: 'Call Asha', start: '2026-12-14T10:00:00Z' }]} onRangeChange={({ from, to }) => load(from, to)} onEventClick={open} />`: day, week, month, year and agenda views, overdue and due-soon colours |
| Survey stepper | `SurveyStepper, missingAnswers` | `<SurveyStepper sections={sections} answers={answers} onChange={setAnswers} onSubmit={send} />`: one section per step, required answers checked before moving on |
| Image library | `ImageLibrary, uploadProblem, fileSize, IMAGE_TYPES` | `<ImageLibrary images={images} groups={['Logos']} limit={20} onUpload={(file, group, progress) => …} onRename={…} onMove={…} onReplace={…} onDelete={…} />`: type and size checked uploads with progress, preview, rename, move, replace, copy link, confirmed delete; `onSelect` turns it into a picker |
| Email status | `createEmailStatusStore, EmailStatusProvider, EmailStatusBadge, useEmailStatus` | `const store = createEmailStatusStore((emails) => lookup(emails), (email) => verify(email))`, then `<EmailStatusProvider store={store}>…<EmailStatusBadge email={row.email} /></EmailStatusProvider>`: every badge on a page shares one batched lookup (200 per call); "Check" verifies one address |
| Jobs | `JobsDrawer, JobProgressCard, jobCounts, jobStats` | `<JobsDrawer kind="lead-rescore" />` in a page header: a badge with the running count, and a drawer listing jobs live with progress, counters, failures, Cancel, Retry, Dismiss and "Clear finished" |

### Languages

The screens speak the language each person chose (account menu), else the organization's default; dates, times, numbers
and currency follow it. English is the source and the fallback: texts stay plain English in the code, and a text
without a translation shows in English. The Localization portal owns the translations, the engine serves them, and
`PortalApp` loads them before a page opens (`src/i18n/`).

Without doing anything, a portal already speaks the language in: the shell, every shared component and message, and all
that its `portal.json` names (portal, modules, fields, help, options, figures, charts, menu). For the texts of its own
pages it uses:

| Block | Import | Use |
| --- | --- | --- |
| A text | `t` | `t('Save')`, `t('Deleted “{{name}}”.', { name })`; `t('Open', undefined, 'leads.stage')` for the wording of one module or field |
| A text that counts | `tn` | `tn(n, '{{count}} lead', '{{count}} leads')`: every plural form of the language |
| A text in a constant | `msg` | `const LABELS = { open: msg('Open') }` at the top of a file, `t(LABELS[state])` where it shows |
| Dates and numbers | `dateText, dateTimeText, numberText, relativeText, formatPattern, countryName` | as the organization writes them, with the names of the language; `formatDate`, `formatDateTime` and `formatValue` already use them |
| The language | `uiLanguage, uiLocale` | `new Intl.NumberFormat(uiLocale(), …)`; `uiLanguage()?.rtl` |

Rules: call `t()` while rendering, never in a constant; give it one whole sentence as a plain string (no `+`, no
`${…}`), with `{{names}}` for the values; never pass it what people typed. Then run
`node ui/scripts/texts.mjs <portal id>` (from `core/platform`) and keep the file it writes, `web/public/texts.json`:
the portal's server tells the Localization portal about those texts when it starts. A new `t()` in this package needs
`node ui/scripts/texts.mjs` (a test checks it). In tests, `renderPage(ui, { language: { code: 'hi', texts: { Save: 'सहेजें' } } })`.

For a language written from right to left the page gets `dir="rtl"` and every style is mirrored; use `Box`, `sx` and
`styled` (not the `style` attribute) for anything with a left or right. Charts, the code editor and widget dragging
stay left to right.

### Guided tours

Tours come from `portal.json` (`tours`, see `core/platform/README.md`); every portal also has the short one, `start`. To
point a step at a part of your page, give that part `data-tour="filters"` and the step `"target": "filters"`; a step whose
part is not on the screen shows in the middle. `playTour(id)` plays one again, as the account menu does. In tests the
session says which ones were taken (`tours: ['start']`).

### Engine client hooks

| Hook | Import | Use |
| --- | --- | --- |
| Saved layout | `useSavedLayout, loadLayout, saveLayout, resetLayout` | `const layout = useSavedLayout<Item[]>('crm-home', { validate: isItems })` → `{ value, loading, error, save, reset }`, painted from localStorage first |
| Saved views | `useTableViews, listViews, createView, updateView, deleteView` | `const views = useTableViews<State>('crm-leads')` → `{ views, create, update, remove, reload }` |
| Live push | `useOrgStream, useEventStream, subscribeStream` | `useOrgStream({ record: (e) => … }, { onResync: reload })`: one shared `EventSource` per URL; `onResync` runs on `resync` and after every reconnect |
| Jobs | `useJobs, useJob, cancelJob, retryJob, dismissJob, dismissFinishedJobs` | `const jobs = useJobs({ kind: 'lead-rescore' })`; `const { job } = useJob(id, { onDone: reload })` |
| Deleting many | `useBulkDelete, undoBulkDelete, canUndo` | `<DataTable … selectable bulkActions={useBulkDelete(module)} />`: deletes the ticked rows, a range or everything found as a job, after a confirm; `ModuleSection` and `ModuleDataTable` have it already |
| Change log | `ChangeLogButton, ChangeLogDrawer` | `<ChangeLogButton module={module} view={query} />`: who changed what in the list on screen; on every module table already (`changeLog={false}` leaves it out) |
| Told on this page | `jobStarted, recordsChanged, onRecordsChanged` | `jobStarted(job)` shows a job you started in the header at once; `onRecordsChanged('leads', reload)` hears that a job changed a module's records |
| Staff | `useStaffSearch, searchStaff, staffByEmails` | `const { items } = useStaffSearch(query)` (debounced 250 ms) |
| The organization's lists | `useChoices` | `const types = useChoices('leads', 'type')` → `{ options, label(value), offered(current?), initial(preferred) }`, with the options this organization added, renamed or hid |
| Organization | `useOrgSlug, asError` | the open organization's slug (or a given one) |

## Engine contract

The UI calls only the engine's shared building blocks, documented in full in `core/platform/README.md` ("Shared
building blocks"). All paths are under the open organization, with the cookie session and the write guard that
`request()` adds.

| Block / hook | Routes |
| --- | --- |
| `DataTable` saved views, `useTableViews` | `GET /api/o/:org/views/:table` → `{ items: View[] }` (default first); `POST …/views/:table` `{ name, state, isDefault? }` → 201 `View` (422 `{ fields: { name } }`); `PUT …/views/:table/:id` `{ name?, state?, isDefault?, version }` → `View` (409 when stale); `DELETE …/views/:table/:id` → 204 |
| `DashboardGrid`, `useSavedLayout` | `GET /api/o/:org/layouts/:board` → `{ board, layout, updatedAt }` (`layout: null` when never saved); `PUT` `{ layout }` (64 KB at most); `DELETE` → 204 (back to the default) |
| `useOrgStream`, `useJobs`, `useJob` | `GET /api/o/:org/live` (server-sent events): `ready`, `job` (a `Job` with `mine` and `canCancel` for the viewer), `record` `{ module, id, action, version, by }`, `resync`, and extensions' own `<portal>.<name>` events |
| `JobsDrawer`, `useJobs`, `useJob` | `GET /api/o/:org/jobs?kind=&status=&mine=1&pageSize=` → `{ items, total, page, pageSize }`; `GET …/jobs/:id`; `POST …/jobs/:id/cancel` → `Job`; `POST …/jobs/:id/retry` → 201 new `Job`; `POST …/jobs/:id/dismiss` → 204; `POST …/jobs/dismiss-finished` → `{ dismissed }` |
| `useBulkDelete`, the header's jobs | `POST /api/o/:org/bulk-delete/:module` `{ ids }` or `{ view, from?, to?, count? }` → 201 `Job`; `POST /api/o/:org/jobs/:id/undo` → 201 `Job` |
| `ChangeLogDrawer` | `GET /api/o/:org/changes/:module?record=&field=&action=&by=&page=&pageSize=` → `{ items, total, page, pageSize }` |
| `AccessDrawer` | `GET /api/o/:org/access?q=`; `PUT /api/o/:org/access/:email` `{ readOnly, pages }` |
| `Tours` | `PUT /api/tours/:id` → 204 |
| `StaffPicker`, `useStaffSearch` | `GET /api/o/:org/staff?q=&limit=` (1 to 50) and `?emails=a,b` (100 at most) → `{ items: Array<{ email, name, role }> }` |
| `PortalApp`, the language menu | `GET /api/o/:org/i18n/:locale` → `{ locale, texts, places }`; `PUT /api/o/:org/language` `{ language }` (`null`: the organization's) → `{ locale, chosen }` |
| `ModuleDataTable` | the module list, `GET /api/o/:org/m/:module?q=&f.<field>=&sort=&dir=&page=&pageSize=` |

```ts
type Job = {
  id: string; kind: string; label: string; url: string;
  status: 'running' | 'completed' | 'failed' | 'cancelled';
  total: number; succeeded: number; failed: number; percent: number | null;
  failures: Array<{ id: string; message: string }>; stats: Record<string, number>;
  params: unknown; result: unknown; errorMessage: string;
  startedBy: string; retryOf: string | null; createdAt: string; updatedAt: string; finishedAt: string | null;
  dismissed: boolean; mine: boolean; canCancel: boolean;
};
type View<S> = { id: string; table: string; name: string; state: S; isDefault: boolean; version: number; createdAt: string; updatedAt: string };
type StaffMember = { email: string; name: string; role: 'owner' | 'admin' | 'member' };
```

The rest stays with the portal. The email status store takes the portal's own lookup and verify calls. The image
library takes callbacks, so a portal can wire it to the engine's image groups (`/api/o/:org/media/:module/:id…`) or to
its own store. Mentions and filter counts are also the portal's functions.

## Dependencies

Runtime: React 19, MUI 9, react-router-dom 7, chart.js with react-chartjs-2, date-fns, zod, tiptap 3 (rich text and
mentions), CodeMirror 6 (code editor), DOMPurify (sanitising HTML), modern-screenshot (dashboard PNG) and
write-excel-file (Excel export). The editors and Excel export are loaded on first use, so pages that do not use them do
not download them. All of them are MIT, Apache-2.0 or BSD licensed.

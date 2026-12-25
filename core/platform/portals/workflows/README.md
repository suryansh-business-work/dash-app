# Workflows portal

Work that runs by itself (workflows.dashapp.cloud): a drawing of steps, started by hand, at set times or by what happens in any portal, with every run kept.

- `portal.json`: workflows, AI decisions, lessons and messages. All but the lessons are `"writes": "extension"`.
- `server/`: the `portal-workflows` crate, the engine plus this portal's extension. Drawings, versions, runs, steps, questions, schedules and settings are collections of its own.
- `web/`: the pages (`web/src/custom.tsx`).

## Pages

| Page | What it does |
| --- | --- |
| Dashboard | Runs, how many succeeded, time, AI tokens, what waits for a person and the latest failures. |
| Workflows | The list with each one's last 30 days. A new one starts from a template, from a description that AI draws, or empty. |
| A workflow | The builder (drag, connect, undo, zoom, tidy up, change with AI, figures on the steps), its runs, figures with AI's ideas to improve it (one press draws an idea into a new version), versions, and details. |
| Runs | Every run one may see. A run shows each step's input, output, time and error, follows along live, can be replayed on the drawing, paused, stopped, retried, run again, undone and rated. |
| Approvals | Questions runs ask people, answered with a press. |
| Schedules | Live workflows on a clock, in a time zone, with the next times shown before saving. |
| AI decisions, Lessons | What AI chose and how sure it was; whether it was right; the rules the next decisions hear. |
| Settings | Limits, safety, emails, and "Pause everything". |

## How a run works

A run is a record in `flow_runs`, its steps in `flow_steps`. The background job `workflow-run` takes the steps that are ready, writes each one down before and after, and starts the steps behind it. A job that is cut off (a restart) is picked up again by the tick every 15 seconds: finished steps are not repeated. A step that was cut off in the middle of something that cannot be repeated safely is not repeated either.

Steps:

- **Portals**: create, update or delete a record (a deleted record can be brought back from the portal's bin), send a message, run a workflow.
- **AI**: write text or data, decide (one of the choices, with how sure it is; below the limit it asks a person, takes the "not sure" exit or stops), agent (below).
- **Logic**: condition, switch, for each, merge, wait.
- **Data**: set values, change a list, web request.
- **People**: ask a person (with a time limit), tell the team. **Finish** ends a run early.

A step reads values as `{{input.key}}`, `{{event.values.key}}`, `{{steps.id.key}}`, `{{vars.key}}`, `{{item}}`, with pipes such as `{{ input.name | upper }}`. Steps that reach outside can be tried again, skipped or led to an error exit when they fail.

A **test** runs the latest version and sends or changes nothing.

### The AI agent

The step gets a goal and works in turns. Each turn AI picks one tool and says why; the portal does it and tells the next turn what came back (`server/src/agent.rs`). The step names what it may do: the records it may change (`portal.module`), the web addresses it may read, and whether it may email colleagues, message people outside and ask a person. Everything else is refused, and told to the AI. It ends with its answer, after its turns are used up, or when it does the same thing three times.

Every turn and every action is a pass of its own with the log saved in between, so a restart does nothing twice. The log is on the run's page, and "Undo" puts back what the agent changed or deleted. The step may also name records it may look at (`reads`, as `crm.leads`): the `read_records` tool reads one record by id, or searches (words and field filters, ten records at a time). The portal answers as the person the run acts for, so the agent sees only what that person sees, and `private` fields stay out. A look changes nothing and is not undone.

### Trust

A change in a portal of "Ask before changing", and every message an agent writes to people outside, waits for an owner or admin. An owner or admin can trust such a step on the drawing. Trust belongs to the step's exact settings: once they change, it asks again. Only people give trust; no MCP tool does.

### Safety

- The web request goes to public https addresses only. Every address of the host is checked and the connection goes to exactly those; no redirects, a time limit, at most 256 KB. Headers that carry keys are refused: keys live in Integrations.
- A record is changed with the rights of the person the run acts for: whoever started it by hand, else whoever made the workflow live.
- Settings name the portals that always ask an owner or admin first, the ones never changed, and the hosts that may be called.
- Limits, per workflow and per organization: steps and AI tokens in a run, runs in 24 hours, runs at the same time.
- Loops: an event passes on its `hops` and a chain ends at four. A workflow never starts on its own traffic, and workflows that run each other go three deep.
- Values of fields a portal marks `private`, or that it did not name in its definition, are not kept from events; the portals tell this themselves (`records.definitions()`).

`server/src/known.json` (the modules and fields offered in the builder) is copied from the portals' definitions. It only feeds suggestions: any other module can be typed, and the target portal checks every write. Refresh it when portals change.

## Who may do what

- **Owners and admins**: everything. Only they make a workflow live or pause it, keep schedules, review decisions, write lessons and change settings.
- **Members**: draw drafts, change and test their own, run live ones by hand (when the workflow allows it), and see their own runs and those of their workflows. Decisions and messages they see are those of runs that acted for them.
- A question is answered by the people the step names, else by owners and admins. Whoever started the run does not approve it when someone else can.

## API (`/api/o/:org/...`)

| Route | What it does |
| --- | --- |
| `GET`, `POST flows` | The list; a new draft (`name`, and `template`, `copyOf` or `drawing`). |
| `GET`, `PUT`, `DELETE flows/:id` | One with its drawing and problems; its details; delete (not while live). |
| `PUT flows/:id/drawing` | Saves a new version. `base` is the version it was drawn on; a newer one answers 409. |
| `GET flows/:id/revisions`, `revisions/:n`, `POST flows/:id/restore` | Versions, and bringing one back as the newest. |
| `POST`, `DELETE flows/:id/live` | Makes the newest version live; pauses it. |
| `POST flows/:id/run` | Runs the live version, or tests the newest (`test: true`), with `inputs`. |
| `GET flows/:id/figures?days=` | Runs, success, trust, and the same per step. |
| `GET`, `PUT flows/:id/trust` | Which steps act without asking, with how people answered them; trust one or take it back (`node`, `trusted`, `revision`). |
| `GET`, `POST flows/:id/ideas`, `POST`, `DELETE flows/:id/ideas/:idea` | AI's ideas from the last 30 days; new ones; draws one into a new version; puts one aside. |
| `GET flow-catalog`, `flow-templates`, `POST flow-drafts` | What the builder offers; templates; a drawing by AI (new, or a change of `drawing`). |
| `GET flow-dashboard?days=&offset=` | The dashboard; `offset` is the viewer's minutes from UTC. |
| `GET flow-runs`, `flow-runs/:id` | Runs (`workflow`, `status`, `trigger`, `test`, `page`, `pageSize`); one with its steps. |
| `POST flow-runs/:id/:action` | `pause`, `resume`, `stop`, `retry`, `rerun`, `undo` (`deleteCreated: true` also deletes the records the run created), `rate`. |
| `GET flow-approvals?status=`, `POST flow-approvals/:id` | Questions, `open` or `closed`; an answer (`choice`, `comment`). |
| `POST flow-decisions/:id` | A verdict (`right`, `better`, `lesson`). |
| `GET`, `POST flow-schedules`, `PUT`, `DELETE flow-schedules/:id`, `GET flow-schedules/preview` | Schedules; the next times of a `cron` in a `zone`. |
| `GET`, `PUT flow-settings`, `POST flow-settings/pause-all`, `resume-all` | Settings; stop and resume everything. |

Live push: `workflows.run` and `workflows.approval` on the organization's stream.

## Events

Out:

- `workflows.runs.updated`: how a run ended (`name`, `status`, `workflow`, `trigger`, `person`, `error`, `steps`, `tokens`, `changes`, `seconds`). When the run is about a phone call it also has `call`: the call's id when a call started the run (`communications.calls.*`), else the `call` of the event that started it or of the run's inputs (an id or the carrier's reference). and `path`, its steps (`key`, `title`, `status`, `error`, at most 40). Communications shows them as lines in that call's timeline.
- `workflows.messages.created`: `channel` (email, sms, whatsapp, slack), `recipient` (for Slack, the channel), `subject`, `body`, `template`, `status: "queued"`. Integrations sends it. "Tell the team" writes one per colleague by email and one to the Slack channel when it is set to.
- `workflows.notices.created`: `recipient`, `title`, `text`, `link`. "Tell the team" with **In the app** switched on writes one per colleague; the Employee portal puts it into that person's notices (kind "From workflows", on the bell only).
- `workflows.record-actions.created`: `portal`, `module`, `action` (create, update, delete, restore, get, find), `record`, `search`, `values`, `person`, `platformAdmin`, `run`. The portal named in it does it with that person's rights. `get` and `find` only read and are for the AI agent.

In:

- `integrations.deliveries.created`, `.updated` with `source: "workflows.messages:<id>"`: how the sending went. The step goes on.
- `<portal>.record-action-results.created` with `source: "workflows.record-actions:<id>"`: `status`, `record`, `before`, `after`, `error`. Only the portal that was asked is believed. `before` is kept, so a run can be undone: changes are put back, deleted records restored, and with "delete what it created" the records it made are deleted (into the portal's bin).
- `*.*.created`, `.updated`, `.deleted`, `.restored` of every portal: start the live workflows that wait for them, when their rules fit. The same event never starts a workflow twice.

## MCP tools

- Read: `workflow_figures`, `list_workflows`, `get_workflow`, `workflow_building_blocks`, `list_workflow_templates`, `draw_workflow`, `list_workflow_versions`, `list_workflow_runs`, `get_workflow_run`, `list_workflow_approvals`, `list_workflow_schedules`, `list_workflow_ideas`, `workflow_settings`.
- Write: `create_workflow`, `save_workflow_drawing`, `restore_workflow_version`, `rate_workflow_run`, `review_ai_decision`, `save_workflow_schedule`, `suggest_workflow_ideas`, `apply_workflow_idea`, `dismiss_workflow_idea` and the ones below.
- Write, asked again first: `pause_workflow`, `delete_workflow`, `run_workflow`, `control_workflow_run` (also `undo`), `answer_workflow_approval`, `delete_workflow_schedule`, `pause_all_workflows`.

No tool makes a workflow live or trusts a step: that is for a person, in the portal.

## Tests

- Rust (`server/src/tests/` and beside the code): every step, waits and restarts, starts, schedules, limits, who may do what, versions, undo, AI answers, the web request guard and the tools.
- Web (`web/src/*.test.tsx`): every page and state, and the drawing's geometry and history.

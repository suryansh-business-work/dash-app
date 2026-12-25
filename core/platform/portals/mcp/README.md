# MCP portal

`mcp.dashapp.cloud`: people connect Claude, ChatGPT, Cursor and other AI apps to the portals they use. An AI app works
**as the person who connected it**, in one organization, with that person's own access and never more. This portal is the
sign-in (OAuth 2.1), the list of connected apps and personal tokens, the catalogue of tools, the log of calls, and the
organization's rules. The tools themselves live in each portal, at `https://<portal>.dashapp.cloud/mcp`.

## Pages

| Section | What it shows |
| --- | --- |
| Overview | Calls, failures, time, people and working connections over 7, 30 or 90 days; calls per day; the most used tools, apps, portals and people |
| Connect an AI app | The address of each portal with a Copy button, and the steps for Claude, Claude Code, ChatGPT, Cursor, VS Code, Gemini CLI and others |
| Connected apps | Apps people allowed: whose, which portal, read or change, last used, Stop. Own for everybody, all for owners and admins |
| Personal tokens | Tokens for scripts: name, portals, read or change, 7 to 365 days. Shown once |
| Shared connectors | Tools of one portal that a member shares with somebody outside (a partner, a client): who it is for, which tools, read or change, how long, the link and its answer, last used, Stop. Own for everybody, all for owners and admins |
| Tools | Every tool of every portal the person may open: search, parameters, reads / changes data / asks first, who may use it, an example call |
| Ready-made prompts | Prompts to copy into an AI app, with blanks to fill in: nine that come with the portal, and the organization's own |
| Own prompts | The organization's prompts (module `prompts`): members read, owners and admins write. `{{value}}` is a blank, `{{value|fallback}}` one with a usual answer |
| Coverage | For owners and admins: what each portal's tools can do and which portals have none |
| Calls | Each call: when, who, app, portal, tool, result, time, the reason the app gave. Kept 180 days |
| Settings | The organization's rules, the guard against prompt injection, and the prices of AI models that the cost of calls is worked out with. Everybody reads them, owners and admins change them |

Three pages stand outside the portal (`web/src/main.tsx`): `/authorize`, where an app asks for permission, `/guide`,
the public page on how to connect an app, and `/share/<code>`, the page of somebody a connector was shared with.

## Shared connectors (a limited connector for somebody outside)

A member who may use AI apps in a portal lets a partner, a client or a freelancer, who has no seat and no MCP access of their
own, use a few tools of that portal through their own AI app. The member picks the portal, the tools (ones that read or
change data; never the ones that ask first, like deleting; never a tool the member may not use, the organization switched
off, or that changes data in a read-only organization), who it is for, and how long it works (7, 30 or 90 days from the day
it is allowed). The answer is a link, shown once (only its hash is kept).

1. The outsider opens `/share/<code>` (no sign-in; the link is the proof, so send it only to them). The page says who
   shared it, in which organization, the portal, every tool with whether it reads or changes data, how long it works, and
   that it works as the member and is logged. They allow or decline. The link answers once and waits 7 days.
2. A yes makes the connector's address `https://mcp.<domain>/api/shared/<secret>/mcp`, shown once (only its hash is kept).
   They add it in their AI app as a remote MCP server; it needs no other sign-in.
3. The address is MCP over HTTP with plain JSON answers (`initialize`, `ping`, `tools/list`, `tools/call`). It shows and
   runs **only the shared tools**: nothing else of the portal, and nothing of this portal. A call goes to the portal's own
   `/mcp` as the member (the same one-minute signed token as the gateway), so the portal checks access, rules, limits and
   writes the call in its log under the name `Shared: <name>` with the connector's id. A tool that changes data needs a
   `reason`. The guard against prompt injection looks at what is sent and what comes back.
4. It stops at once when the member or an owner or admin stops it, when its time is over, when the member is removed or loses
   the portal, when the organization switches AI apps or the portal off, or (for a tool that changes data) makes AI apps read
   only. Every call also counts against the member's calls per hour.

A shared connector is not a connection or a token: it has no grant in the other portals, so it cannot be used at a portal's
`/mcp` or in the gateway. Not built: a tool that asks first (deleting) through a shared connector, and a limit of tools
at the portals' own `/mcp` for a person's own app (that needs the engine).

## One connector for every portal

Connect an AI app to this portal (tick every portal it needs) and it reaches the tools of all of them through this portal's
`/mcp`. `search_ai_tools` and `list_portal_tools` find a tool, `describe_ai_tool` shows the values it takes, `call_portal_tool`
runs one that reads and `change_in_portal` one that changes data (with the reason, and `confirm` for a tool that asks first).
A call goes to that portal's own `/mcp` as the same person with a signed token of one minute for that portal only, so the
portal checks access, rules, limits, reason and confirmation itself and writes the call in its own log. The gateway adds:
the connection must have been made for that portal, a read-only connection or organization cannot change data, and the
guard below. It also works for the file tools of the Uploads portal and every other portal's special tools. The operator's
`MCP_TOKEN` has no person to act as and uses each portal's own address.

## Guard against prompt injection

Text people wrote (a lead's note, a mail, a file) reaches the model through tool answers. The gateway looks at the values an
app sends and at the answers it gets back (phrases like "ignore all previous instructions", fake role or system messages,
chat-template tokens, tool-call markup, invisible Unicode, image links that carry data out). The organization chooses in
Settings: **block** (default: values with a takeover phrase are refused and nothing is sent; answers are only flagged),
**warn** (values go through and the answer says what was found) or **off**. Answers are never refused, since they are real
data: found phrases are flagged in `guard.flags` with their path, and invisible characters are removed. `get_ai_guard` shows the mode.

## Who may do what

- A connection or token belongs to one person, one organization, and the portals it was made for. On every call the portal
  looks the person up again: a removed or blocked member, a suspended organization, or a portal the person may no longer
  open ends it at once.
- **Read only is the default.** An app may change data only when it asked for it, the person switched it on, and the
  organization is not read-only. A portal's own tools are for owners and admins unless it marks them `.for_members()`.
- Deleting and other steps marked `.confirmed()` are refused until the call says that the person agreed.
- AI apps can list and end connections and read the log; they can never make a connection or a token, or change the rules.
- New organizations start with: AI apps on, every portal, owners and admins only, 1000 calls an hour per person and portal.
- `MCP_TOKEN` (the operator's server secret) keeps working as before, as `mcp@<portal>`; its calls are in the log too.

## Sign-in (OAuth 2.1)

1. A portal's `/mcp` answers 401 with `resource_metadata`; its `/.well-known/oauth-protected-resource` names this portal.
2. `GET /.well-known/oauth-authorization-server` lists the endpoints. The app registers itself (`POST /api/oauth/register`;
   limited per address; only `https`, `localhost` and a few known app schemes may be return addresses).
3. `/authorize` shows the app's own name as unchecked, where the answer goes, the portal, the person, the organization and
   what it may do. PKCE with S256 is needed and the return address must be exactly a registered one.
4. `POST /api/oauth/token` swaps the code (60 seconds, once) for an access token (10 minutes, signed, for one portal) and a
   refresh token that changes on every use (30 days unused, 90 days in all). Using a code or an old refresh token twice ends
   the connection.

Codes, refresh tokens and personal tokens are kept only as hashes. The signing key is stored sealed with `MCP_TOKEN`; the
portals get only the public key. Changing `MCP_TOKEN` makes a new key, so access tokens then have to be refreshed.

Not supported: client ID metadata documents, and other ports than the registered one on `localhost` (register again, or
use a personal token).

## Routes

| Route | Who | What |
| --- | --- | --- |
| `GET /api/o/:org/mcp/connect` | member | the portals with address and why one cannot be used |
| `GET /api/o/:org/mcp/connections?q=&f.kind=&f.status=&mine=1&page=&pageSize=` | member (own), owners and admins (all) | connections and tokens |
| `POST /api/o/:org/mcp/connections/:id/revoke` | its person, owners and admins | ends it everywhere |
| `POST /api/o/:org/mcp/tokens` `{ name, portals, write, days }` | who may use AI apps | 201 `{ connection, token }`; 20 working tokens per person |
| `GET`, `PUT /api/o/:org/mcp/settings` | member reads, owners and admins change | the rules; `version` guards against overwriting (409 `{ current }`) |
| `GET /api/o/:org/mcp/tools` | member | the tools of the portals the person may open |
| `GET /api/o/:org/mcp/calls`, `GET …/mcp/usage?days=` | member (own), owners and admins (all) | the log and its figures |
| `GET /api/o/:org/mcp/prompts` | member | the built-in prompts and the organization's own, each cut into text and blanks |
| `GET`, `PUT /api/o/:org/mcp/guard` | member reads, owners and admins change | block, warn or off; `version` guards against overwriting (409 `{ current }`) |
| `GET /api/o/:org/mcp/coverage` | owners and admins | what the tools of each portal cover |
| `GET`, `PUT /api/o/:org/mcp/prices` | member reads, owners and admins change | the prices; `version` guards against overwriting (409 `{ current }`) |
| `/api/o/:org/m/prompts` | member reads, owners and admins write | the organization's own prompts |
| `GET /api/oauth/request`, `POST /api/oauth/decision` | signed-in person | what `/authorize` shows, and the answer |
| `GET /api/o/:org/mcp/shares?q=&f.status=&mine=1&page=&pageSize=` | member (own), owners and admins (all) | shared connectors |
| `POST /api/o/:org/mcp/shares` `{ name, partner, portal, tools, days }` | who may use AI apps in that portal | 201 `{ share, link }`; 20 waiting or working per person |
| `POST /api/o/:org/mcp/shares/:id/revoke` | its member, owners and admins | stops the link and the connector |
| `GET /api/shared/offer?code=`, `POST /api/shared/decision` `{ code, allow }` | the outsider, no sign-in | what the page shows; their answer (a yes answers the connector's address once) |
| `POST /api/shared/<secret>/mcp` | the outsider's AI app, no sign-in | the shared connector |
| `POST /api/oauth/register`, `/token`, `/revoke` | AI apps | OAuth |

## Events

| Event | Direction | What |
| --- | --- | --- |
| `mcp.access.snapshot` | out, to every portal | the public key, connections (hashes only) and rules; changes at once, everything again every 6 hours |
| `mcp.tool-requests.created` | out | asks every portal to tell its tools |
| `mcp.settings.updated`, `mcp.prices.updated`, `mcp.guard.updated`, `mcp.connections.*`, `mcp.shares.*` | out | for the Logs portal (a shared connector's record, never its link or address) |
| `<portal>.mcp-tools.snapshot` | in | a portal's tools |
| `<portal>.mcp-calls.created` | in | one call: who, app, tool, result, time. Never its arguments or its answer; `askedChars` and `answerChars` (only their lengths) are kept when a portal tells them, and give the estimated tokens and cost. The engine sends them, so cost shows once prices are set |

## MCP tools

`list_ai_connections`, `ai_usage`, `list_ai_calls`, `search_ai_tools`, `list_portal_tools`, `describe_ai_tool`, `call_portal_tool`,
`get_ai_rules`, `get_ai_guard`, `list_ai_prompts`, `get_ai_prompt` read, `change_in_portal` changes data in another portal (reason needed),
and `ai_tool_coverage` for owners and admins; `end_ai_connection` ends a
connection (needs a reason and a yes). `list_shared_connectors` lists the shared connectors and `end_shared_connector` stops
one (a reason and a yes); an AI app never shares a connector. Each person gets the same rows as on the pages.

## Tests

`cargo test -p portal-mcp` (needs a MongoDB replica set in `TEST_MONGODB_URI`) runs the whole sign-in against a second
portal: another organization, removed members, suspended organizations, expired, ended and reused tokens, wrong return
addresses, missing PKCE, asking for more than allowed, and read-only mode. `npm test` in `web/` covers the pages. After
changing texts on the pages run `node ui/scripts/texts.mjs mcp` from `core/platform`.

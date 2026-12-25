# Standards Portal

A local web portal to manage this standards repository:

- **Standards**: read, edit and create the files in `standards/`. New standards are linked from `agent.md` automatically.
- **Create app**: describe the app; the `create-app` skill (Claude Code or Codex) plans it against the standards and builds it in `apps/`, with a live log. You can cancel a run.
- **Projects**: every app, with an overview (brief info and charts), its **Prompts** (change the app with a prompt), integrations, release and log. Apps already in `apps/` that the portal did not create (built with `/create-app` elsewhere and pushed) are added at startup; on a server the container updates its copy of the repository first.
- **Portals**: every app gets its own CRM, Tech, Marketing, Communication and Analytics portal, each with its own MongoDB database. See [Portals (per app)](#portals-per-app).
- **Publishing**: after a successful run, the portal commits the app and pushes it to `staging`; CI checks it and sends test builds to Google Play internal testing and TestFlight. See [Prompts and publishing](#prompts-and-publishing).
- **Configuration**: edit `agent.md`, the create-app and update-app skills, the root workflows and other config files. Set the portal defaults (agent, Claude permission mode, CLI paths, Auto publish).

## Run

```sh
cd core/portal
npm ci
npm run db:start   # local MongoDB replica set
npm start          # builds the UI and starts the server
```

Open http://localhost:4800, create an account on the sign-up page, and sign in. Use `npm run serve` to start without rebuilding.

## Run on a server

The portal also runs as a container behind a TLS proxy; https://app.dashapp.cloud is deployed this way by [dashapp-deploy.yml](../../.github/workflows/dashapp-deploy.yml) (see [core/dashapp](../../core/dashapp/README.md)). The `Dockerfile` builds the UI and runs the server with git installed; `docker-entrypoint.sh` clones the repository into `/repo` on first start. With no public origin set, nothing below changes local use.

| Variable | Purpose |
| --- | --- |
| `PORTAL_PUBLIC_ORIGIN` | The https origin, e.g. `https://app.dashapp.cloud`. Its host and origin pass the DNS-rebinding and cross-site checks, and the session cookie becomes `Secure`. |
| `PORTAL_ALLOWED_EMAILS` | Comma-separated emails that may sign up. On a public portal nobody else can; everyone signs in with their own account. |
| `PORTAL_TRUST_PROXY` | `1` to take the client IP from `X-Real-IP` for rate limits and login history. Only behind a proxy that sets it. |
| `PORTAL_BIND_HOST`, `PORTAL_PORT` | Listen address (`0.0.0.0` in the container) and port (4800). Publish the port on 127.0.0.1 only. |
| `PORTAL_REPO_ROOT`, `PORTAL_REPO_URL`, `PORTAL_REPO_BRANCH` | Where the repository clone lives, what to clone and which branch. |
| `PORTAL_MONGODB_URI`, `PORTAL_DATA_DIR` | Database and data folder (the encryption key for saved secrets lives in the data folder). |
| `GITHUB_TOKEN` | Optional fine-grained token with contents write on the repository, so publishing can push. Without it pushes fail. |
| `PORTAL_SSO_PRIVATE_KEY_FILE`, `PORTAL_SSO_COOKIE_DOMAIN` | Ed25519 key that signs the `dashapp_sso` cookie, and its domain (`.dashapp.cloud`), for the [organization portals](../platform/README.md). |
| `PORTAL_AMQP_URL` | RabbitMQ: organization and member changes go to the portals as `superadmin.*` events. Without it nothing is sent. |
| `PORTAL_SMTP_URL`, `PORTAL_MAIL_FROM` | The mail relay for access details and forgotten passwords. Without it passwords are shown once instead, and "Forgot password?" says so. |
| `PORTAL_GOOGLE_CLIENT_ID`, `PORTAL_GOOGLE_CLIENT_SECRET` | An OAuth client (web application) of Google for [Continue with Google](#accounts). Its redirect address is `<origin>/api/auth/google/callback`. Without both the button is not there. `PORTAL_GOOGLE_AUTH_URL` and `PORTAL_GOOGLE_TOKEN_URL` put a test server in Google's place. |
| `PORTAL_STRIPE_SECRET_KEY`, `PORTAL_STRIPE_WEBHOOK_SECRET` | Lets companies [pay their plan](#super-admin-organizations-and-portals) with Stripe. Webhook address: `<origin>/api/pay/stripe`, events `checkout.session.completed`, `customer.subscription.updated`, `customer.subscription.deleted`, `invoice.paid`, `invoice.payment_failed`. Turn on Stripe's customer portal for "Change the card". `PORTAL_STRIPE_API` puts a test server in its place. |
| `PORTAL_RAZORPAY_KEY_ID`, `PORTAL_RAZORPAY_KEY_SECRET`, `PORTAL_RAZORPAY_WEBHOOK_SECRET` | The same with Razorpay. Webhook address: `<origin>/api/pay/razorpay`, all `subscription.*` events. `PORTAL_RAZORPAY_API` puts a test server in its place. |
| `PORTAL_CATALOG_FILE` | The portals' catalog (`core/platform/catalog/apps.json`; the image has its own copy). |
| `PORTAL_APP_URL_PATTERN` | A portal's address, default `https://{id}.dashapp.cloud`; locally e.g. `http://localhost:{port}`. |

Agent runs (Create app, Prompts) need the Claude Code or Codex CLI and its credentials inside the container; set the CLI path under Configuration.

## Super-admin (organizations and portals)

On app.dashapp.cloud the portal is also the super-admin of the multi-tenant [organization portals](../platform/README.md)
(`admin`, `crm`, `hr`, … on `<id>.dashapp.cloud`).

- **Super-admins** (sidebar → Super-admins): any super-admin adds another by name and email (an account with a
  temporary password, emailed or shown once), emails the login details again, resets a password, or removes one.
  The `PORTAL_ALLOWED_EMAILS` accounts are listed too but are changed only in the server configuration; nobody removes
  themselves. One role, one set of data: every super-admin sees the same organizations, apps, integrations and
  requests, never split by who made them. Added ones are kept in `platformSuperAdmins` (reloaded every minute).
- **Organizations** (platform admins only: the `PORTAL_ALLOWED_EMAILS` accounts and the added super-admins): add a client organization, upload its
  logo (PNG, JPEG or WebP, up to 256 KB; it shows in the top bar of every portal), and invite people by email with a role:
  owners and admins open every portal, members only the portals ticked for them.
- **Admin access with emailed login details**: when adding an organization, fill in its owner or admin (on by
  default), or use **Give admin access** / the key button on a member. They get an account with a temporary password
  (16 characters, Argon2id-hashed; an existing account keeps its password unless "new temporary password" is ticked,
  which also ends its sessions) and an email built with MJML (`server/platform/credentialsEmail.ts`, HTML and plain
  text) with the sign-in link, their email, the password and their portals. Mail goes to `PORTAL_SMTP_URL` (in
  production the private Postfix relay, `smtp://postfix:587`, from `PORTAL_MAIL_FROM`). When mail is not set up or
  fails, the temporary password is shown once to the platform admin instead; it is never stored or logged.
- **Invitations**: an invited email may sign up even when it is not in `PORTAL_ALLOWED_EMAILS`. Invited people see only
  **My organizations** and the apps they may open, each with its icon, name and description, grouped as in the
  catalog; the standards and app pages stay with platform admins.
- **Partners**: the email of a partner an active organization approved in its Admin portal may sign up and sign in, too,
  and gets one way on: the Client portal's partner page. A partner is not a member. See [Partners](#partners).
- **Login page** (an organization → Login page; owners and admins also find it under My organizations): the
  organization's own sign-in page. See [Organization login pages](#organization-login-pages).
- **Details** (an organization → Details; owners and admins also find it under My organizations): legal name, registration
  and tax number, address, country, currency, language, time zone, the month its year starts in, industry and size. Kept
  once in `platformOrgs.profile` and told to every portal as `profile` of `superadmin.org.upserted` (a portal that does
  not know the field ignores it; it is null until somebody fills it in). A GSTIN has to add up. Rules shared by the
  server and the form: `server/platform/orgProfileRules.ts`.
- **History** (an organization's page, super-admins only): who created, renamed, suspended or changed it, its people, its
  details, its logo and its plan, and when (`platformOrgHistory`). It says which details changed, not their values.
- **Plans** (`/plans`, super-admins only): a name, prices per currency for a month or a year, trial days, how many people,
  which portals (the Admin portal is always one) and the AI spending of a calendar month in US dollars. An empty limit is no
  limit. A plan is given to an organization on its page (Plan), as a trial or not, until a day or without an end. **An
  organization without a plan has no limits.** Its owners and admins see the plan under My organizations. The limits:
  - people: adding one more is refused with the way out (here, and for a change asked in the Admin portal); who is there
    stays, also when a plan with fewer places is given;
  - portals and the end: told to every portal as `plan` of `superadmin.org.upserted` (null without one). A portal that is
    not in the plan, or any portal after the end, says so to the organization's people. Super-admins still open everything;
  - AI: the Integrations portal and the AI portal's `limits/check` refuse calls once the month's spending reached it.

  Changing a plan changes it at once for every organization that has it. Plans are in `platformPlans`, an organization's own
  copy of the limits in `platformOrgs.subscription`. Rules shared by the server and the form: `server/platform/planRules.ts`.
- **Paying online** (Plan of an organization): with the keys of Stripe or Razorpay set, owners and admins choose an offered
  plan and pay on the page of that service. **Off without the keys**; no card detail reaches or is kept by this server.
  - The plan starts when the service says so by a signed webhook. A webhook is only a hint: the server then asks the
    service for the subscription and stores what it answers. Every webhook is written once in `platformPayEvents`, so a
    repeated one changes nothing; the payments are in `platformPayments`, the started checkouts in `platformCheckouts`.
  - A late payment leaves everything open for 14 days and is told to the owners by email. Cancelling keeps it open to the
    end of what is paid. Changing the plan is a new checkout; when it is paid the older subscription ends at once.
  - While it is paid online nobody can give the organization another plan or delete it (409): cancel first.
- **Growth** (`/growth`, super-admins only): organizations by state and country, new ones per month for a year, the ten
  largest by people, and how many people and accounts there are. Counted when the page opens; nothing is stored.
- **New companies** (Plans → New companies): a company can set itself up at `/signup/company`. **Off until a super-admin
  turns it on**, because it lets anybody make an organization; that needs working email and an offered plan with trial
  days. The company's name, its first person and the plan are kept only in a challenge until the code from the email is
  right. Then the account, the organization (its address is made from the name) with that person as owner, and the trial are
  made at once. An address that has an account already gets the same answer and an email that says so. One IP address gets
  six codes an hour and three new companies a day.
- **Apps**: every portal as a tree by group, with its use case.
- **Single sign-on**: signing in sets a `dashapp_sso` cookie on `.dashapp.cloud` (Ed25519 JWT, 12 hours) that every
  portal accepts. A portal without it sends the browser to `/sso?return=…`, which signs in and returns. `/signout`
  ends both.
- **Access changes from the Admin portal**: an organization's owners and admins invite, change, suspend, restore and
  remove people in their own Admin portal. Those changes are checked again and applied here. See
  [Access changes](#access-changes-from-the-admin-portal).
- **Events**: each change is written to an outbox in the same step and published to RabbitMQ with confirms. A portal
  that starts asks for a snapshot and gets every organization and member again. At every connection this server asks
  the Admin portals for the partners of each organization with `superadmin.partners.requested` (no data).

| Route | Who | What |
| --- | --- | --- |
| `GET`, `PUT /api/platform/orgs/:org/profile` | owners, admins, super-admins | Its details; saving takes the `version` it was read with (409 when someone else saved first) |
| `GET`, `POST /api/platform/plans`, `PUT`, `DELETE …/:id` | super-admins | The plans; one that an organization has cannot be deleted (409) |
| `GET /api/platform/orgs/:org/plan` | owners, admins, super-admins | Its plan, how many people it has, the plans on offer, the payment services and the payments |
| `PUT /api/platform/orgs/:org/plan` | super-admins | Gives it a plan, or takes it off (`plan: ""`) |
| `POST /api/platform/orgs/:org/plan/checkout`, `…/manage` | owners, admins, super-admins | The address of the service's page, to pay a plan (`{ plan, currency, provider }`) or to change the card |
| `POST /api/platform/orgs/:org/plan/cancel` | owners, admins, super-admins | Stops paying at the end of what is paid |
| `POST /api/pay/stripe`, `…/razorpay` | the service, by its signature | Webhooks; 400 with a wrong signature, 404 while it is off |
| `GET`, `PUT /api/platform/company-sign-up` | super-admins | May companies sign themselves up |
| `GET /api/platform/growth` | super-admins | The figures of the Growth page |
| `GET /api/auth/company` | public | Whether it is open, and the plans to start with |
| `POST /api/auth/company`, `…/send`, `…/confirm` | public | The form, another code, and the code that makes the company |
| `GET /api/platform/orgs/:org/history` | super-admins | The newest 200 lines of its history |

### Partners

The Admin portal publishes `admin.partner-accounts.snapshot` with a partner of an organization: its emails, and whether it
is active. `server/platform/partners.ts` keeps that in `platformPartners`, only from the source `admin` and only for an
organization that exists; the newest word wins, also when events arrive out of order. An email that is in an active
partner of an active organization

- may sign up and sign in. Signing up takes two steps, because whoever has the address opens the partner page: the form,
  then a six digit code sent to that address (`server/account/signUp.ts`). Until the code is right there is no account,
  session or consent; the form waits ten minutes in `accountChallenges`, with the password as a hash. Five tries, six
  codes an hour to one address, ten requests per IP address in 15 minutes. A server that cannot send email refuses.
  Someone who is also a member, or a super-admin, signs up in one step like everybody else;
- follows the rules of that organization as its members do: minimum age and two-step sign-in. An address that is no
  partner's gets the same refusal as always;
- has no role, no portals and no data of the organization, and is in no member list and no count. `GET /api/auth/me`
  answers `partner: true` when the account is in no organization, `GET /api/platform/me` has the `partnerUrl`, and the menu
  shows only **My partner page** and **Profile**. Every other route answers as it does to an account that is nowhere
  (`partnerAccess.test.ts` goes through all of them);
- keeps its address while the partner is active: the organization changes it first, then the person here.

When the partner is no longer active, or the email is no longer its own, that right ends at once. The account stays, with
only its profile, like the account of someone who was removed from an organization.

### Access changes from the Admin portal

The [Admin portal](../platform/portals/admin/README.md) publishes `admin.member-changes.created` with the change that
was asked for (`invite`, `access`, `suspend`, `restore` or `remove`), and `.updated` with status `cancelled` when it is
taken back. The `superadmin` queue checks the envelope (routing key, source `admin`, organization, record id; anything
else goes to `superadmin.dead`), and `server/platform/memberChanges.ts`:

1. writes the change to `platformMemberChanges` once per organization and id, so a replay changes nothing, and waits a
   moment, so a change that was cancelled while RabbitMQ or this server was away is never applied;
2. checks every rule on its own memberships: who asked is an owner or admin of that organization or a super-admin (and is
   the person who sent the event), nobody changes their own access, only an owner or super-admin changes or makes an
   owner, an owner always stays, the portals exist and a member has at least one;
3. applies it with the code of the super-admin's pages. An invitation creates the account and sends the email with the
   login details; without a mail server the person signs up with that email instead. Suspending ends the membership (the
   Admin portal keeps what the person had), and restoring gives it back;
4. tells the portals with the usual `superadmin.member.upserted` or `.removed`, or refuses with
   `superadmin.member-change.updated` (`data: { org, id, status: "refused", response }`).

A change that failed halfway is tried again every 30 seconds, ten times, and then refused. Settled changes are kept for a
year. When someone changes their email, what waits about them or was asked by them follows to the new address. The MCP operator of a portal (its server token) is no member of an organization, so a change it asks for is refused;
people who connect their own AI app ask as themselves.

### Login pictures and words

Every sign-in page has a picture beside the form (a band above it on phones) with a frosted panel at its bottom that
holds a title and a subtitle. There can be one picture for light and one for dark mode; without a dark one the light one
is used in both, and without any a gradient in the brand's colours is drawn. The panel is light in light mode and dark in
dark mode, and opaque enough that its text reaches 4.5:1 over any picture (tested from black to white). It is solid where
the browser has no backdrop blur and for people who ask for less transparency or more contrast.

- **The standard page** (Configuration → Portal settings → Login page, super-admins only): `/signin`, `/signup` and the
  forgotten password pages.
- **An organization's page**: see below.

| Route | Who | What |
| --- | --- | --- |
| `GET`, `PUT`, `DELETE /api/platform/login-page`, `GET …/image`, `…/image-dark` | super-admins | Read, save (409 when someone else saved first) and reset the standard page |
| `GET /api/login-page`, `…/image`, `…/image-dark` | everyone | What the standard page shows; same limit as below |

### Organization login pages

Every organization can have its own sign-in page at `https://app.dashapp.cloud/login/<link>`. It is the same sign-in
(same accounts, password check, limits and SSO cookie) in the organization's look.

- **Set up by** owners and admins of the organization and by super-admins; a plain member gets 403, anyone else 404, the
  same as for an organization that does not exist. The setup has a live preview (desktop and phone, light and dark).
- **Settings**: on or off, the link, pictures for light and dark mode (PNG, JPEG or WebP, up to 900 KB each, checked by
  their file signature, no SVG) with their description and position (left, right or behind the form), the title and
  subtitle on the panel (the organization's name when there is no title), heading and text of the form, logo (the organization's own
  unless another is uploaded, up to 256 KB), brand colour, a help contact (`mailto:` or `https:` only) and whether
  "Create an account" is shown. The organization's Terms and Privacy pages are linked under the form when it has them:
  they are chosen under Branding in its Admin portal and arrive with `admin.brand.snapshot`
  (`server/platform/legalLinks.ts`; only web addresses, the newest wins). Text on the brand colour is black or white, whichever reaches 4.5:1; one always does.
  The browser makes pictures smaller and encodes them again before upload, which drops camera metadata.
- **The link**: **Create link** proposes a free one from the organization's name and turns the page on; it works after
  Save. 3 to 40 lowercase letters, digits and dashes, unique, not a reserved word, a portal's id or another
  organization's address. Changing it, switching the page off, resetting it or suspending the organization stops the old
  link at once for new requests (browsers keep the public answer for up to a minute).
- **Visitors**: an unknown or switched-off link shows the standard sign-in page and the API gives one 404 for all of it.
  After signing in, a member lands on `/my-organizations/<organization>` (or on `?next=`, the return address of a
  portal). Somebody else is told that their account is not a member; they are not added.

| Route | Who | What |
| --- | --- | --- |
| `GET`, `PUT`, `DELETE /api/platform/orgs/:org/login-page` | owners, admins, super-admins | Read, save (with the `version` it was loaded with; 409 when someone else saved first) and reset |
| `GET /api/platform/orgs/:org/login-page/link?slug=` | same | Is this link free? Without `slug`: propose one |
| `GET /api/platform/orgs/:org/login-page/image`, `…/image-dark`, `…/logo` | same | The saved pictures, also while the page is off |
| `GET /api/login-pages/:link`, `…/image`, `…/image-dark`, `…/logo` | everyone | Only what the page shows; `?portal=` for the look of one portal; 300 requests a minute per IP address |
| `GET`, `PUT /api/platform/orgs/:org/login-page/portals` | owners, admins, super-admins | The looks of the portals; `{ fromPortals }` sends people who open a portal of the organization to this page |
| `PUT`, `DELETE /api/platform/orgs/:org/login-page/portals/:portal` | same | Save or reset the look of one portal: heading, text, panel, picture and colour |
| `GET /api/login-pages/:link/access` | signed in | Does this person belong to the organization? |

**One look per portal** (Login page → Look for each portal): what a portal leaves empty comes from the organization's page. They
are in `platformPortalLooks`. People who open a portal without being signed in go to `/login/<link>?portal=<id>` only when
the organization switched that on; until then nothing changes.

The settings are in the `platformLoginPages` collection, one document per organization with who changed it last, and are
deleted with the organization. The rules shared by the server and the form are in
`server/platform/loginPageSchemas.ts`; the page itself is `src/components/login/LoginFrame.tsx`.

## Database

The portal stores users and sessions in MongoDB, run as a single-node replica set (`rs0`) per the [database standard](../../standards/DATABASE.md).

| Command | What it does |
| --- | --- |
| `npm run db:start` | Starts MongoDB on `127.0.0.1:27017` without Docker or admin rights. On first run it downloads the latest MongoDB server zip from mongodb.org, verifies its SHA-256 and installs it in `%LOCALAPPDATA%\standards-portal`. |
| `npm run db:stop` | Shuts MongoDB down cleanly. |
| `npm run db:status` | Shows whether MongoDB is running. |
| `npm run db:docker` | Alternative: runs MongoDB in Docker with `docker-compose.yml` (needs a working Docker Desktop). |

Set `PORTAL_MONGODB_URI` to use another MongoDB. The portal starts without the database and retries every 5 seconds. The sign-in page shows a warning until MongoDB is reachable (on a server without the commands above).

## Accounts

- Sign up with name, email and password (8–128 characters). Passwords are hashed with Argon2id (19 MiB, 2 passes) using Node's built-in `crypto.argon2`.
- Sessions use a random token in an `HttpOnly`, `SameSite=Strict` cookie. Only a SHA-256 hash of the token is stored. Sessions expire after 24 hours idle or 30 days in total, and MongoDB removes expired sessions with a TTL index.
- Sign-in is rate-limited: 5 failures per account or 20 per IP address in 15 minutes. Wrong passwords and unknown emails get the same message.
- The sign-in and sign-up pages work from 320 px wide, in light and dark (the switch is in the corner), with the keyboard and a screen reader.
- **Continue with Google** (off until its client id and secret are set): signs in to the account with the address Google
  verified. Nobody new is made and nothing is linked. A second step is asked as after a password. State, nonce and the PKCE
  verifier are sealed in a ten-minute cookie of the browser that started. The callback (`GET /api/auth/google/callback`) opens
  no session: the sign-in page asks for it once (`POST /api/auth/google/finish`). Google vouches only for Gmail and Google
  Workspace addresses; a Google account with another address is told to use the password.
- **A sign-in from a new device** is told by email, with the time, the device, its IP address and a button to choose a new
  password (`server/account/newDevice.ts`). A browser is known by a random cookie of its own (`portal_device`, 400 days,
  only its hash is stored, in `accountDevices`), or by the same kind of browser at the same address in the last 90 days.
  The mobile app is known by its kind only, because phones change their address all day. A new password makes every
  device unknown again, except the one it was changed on. The first sign-in of a new account is not told. Without a mail
  server nothing is sent.
- **Forgot password?** on every sign-in page emails a link to choose a new one (`POST /api/auth/forgot { email, page? }`,
  `POST /api/auth/reset { token, password }`). It works once, for 30 minutes, and not after any other password change.
  Only its SHA-256 hash is stored (`passwordResets`), and the token is after the `#` of the address, so no log sees it.
  The answer is the same whether the address has an account or not. Limits: 10 requests and 20 tries per IP address in 15
  minutes, 3 emails per account in an hour. The new password ends every session of the account, and an email says so; a
  portal of an organization that is already open closes as soon as it hears `superadmin.sessions.revoked`. Asking
  changes nothing, so a temporary password keeps working. Without a mail server a super-admin gives a new temporary
  password.
- Every API route except sign-up, its code and its rules, sign-in and its second step, the forgotten password, the app token, the session check and the public [login pages](#organization-login-pages) requires a signed-in user.
- The DashApp mobile app signs in with `POST /api/auth/token` (`{ email, password }`, the same checks and rate limits
  as sign-in) and gets the portals' sign-in token (`{ token, expiresAt, user }`), which it sends as `Authorization:
  Bearer`. For an account with two-step sign-in it answers 401 `code: …` until the same request also has `code` (from
  the authenticator app, or a recovery code).

### Two-step sign-in

Off until a person turns it on or an organization asks for it, so sign-in stays as it was for everyone else
(`server/account/`).

- **Authenticator app** (TOTP, RFC 6238): the QR code is drawn on this server, and no other service sees the key. The key
  is encrypted (AES-256-GCM, the key of the integrations' secrets) in `accountTwoFactor` and is never sent again. A code
  works once: the last step used is kept, so a code that was seen cannot be replayed.
- **Codes sent to them**: by email, or by text message when the Twilio SMS integration is set up and the person has a
  confirmed phone number. Six digits, ten minutes, one use, five tries; only a hash is stored.
- **Recovery codes**: ten, shown once, stored as hashes, each works once. Making new ones ends the old ones.
- **Sign-in**: after the right password the answer is `{ twoFactor: { challenge, methods, channel } }` and no session.
  Tries are counted for the challenge, the account and the IP address, and every wrong answer has the same message.
- **What an organization asks** (My organizations → Security): nothing, any second step, or an authenticator app. People
  without it can sign in, but only reach the page to set it up and get no portal sign-in until they did.
- **Lost phone**: an owner or admin of the organization resets it for a member (not for someone who also belongs to
  another organization; that is for a super-admin), a super-admin for anybody. It needs a reason, their own password and
  second step, signs the person out everywhere, tells them by email, and is kept in `accountSecurityLog`.

| Route | What |
| --- | --- |
| `POST /api/auth/two-factor`, `…/send` | The second step: `{ challenge, method, code }`; send the code |
| `GET /api/profile/two-factor` | What is on, and what the organizations ask |
| `POST /api/profile/two-factor/app`, `…/app/confirm`, `…/app/off` | Turn the authenticator app on and off |
| `POST /api/profile/two-factor/message`, `…/message/confirm`, `…/message/off` | The same for codes by email or text message |
| `POST /api/profile/two-factor/recovery` | New recovery codes |
| `POST /api/profile/confirm/code` | A code to confirm an important change with |
| `GET`, `PUT /api/platform/orgs/:org/security`, `POST …/security/reset` | Owners and admins: the rule, the minimum age, who has it on; reset a member's |
| `POST /api/platform/accounts/reset-two-factor` | Super-admins: reset anyone's |

### Rules for accounts

Super-admins set them under Configuration → Portal settings → Account rules (`GET`, `PUT /api/platform/accounts/policy`); all of them start
switched off.

- **Minimum age** at sign-up, 0 to 120. The date of birth is checked on the server. An organization can ask for more than
  that of the people it invited and of its partners.
- **Terms and privacy policy** with a version. People agree at sign-up, and everyone is asked again when the version
  changes. Every agreement stays in `accountConsents`.
- **Deleting an account**: whether people may delete their own, and after how many days it happens (1 to 90).
  `GET /api/platform/accounts/deletions` lists the requests and the runs of the job.

## Profile

Open **Profile** from the sidebar or the account menu in the header.

- Change your name and optional date of birth.
- Change your email or phone number: a code goes to the old place and one to the new place, and both have to come back
  (`POST /api/profile/contact/start`, `…/confirm`). Memberships and super-admin access move with the email, other devices
  are signed out and both places are told. Nobody learns whether an address has an account. On a server without email the
  password is enough (`PUT /api/profile/email`).
- Turn on [two-step sign-in](#two-step-sign-in) and choose where the codes go.
- Change your password (for example the temporary one from an access email); your other sessions are signed out.
- Upload, change or remove a profile photo. The browser crops it to a square and resizes it to 256 px, which also removes metadata such as location. The server accepts PNG, JPEG or WebP up to 512 KB and checks the file signature.
- Choose your own time zone, date format and time format (`PUT /api/profile/formats`). The account pages and the mail about
  a new device use all three. The portals get the two formats in the sign-in token (`dfm`, `tfm`) and use them before the
  organization's; they show times in the time zone of the device.
- See your last sign-ins (time, result, browser and OS, IP address) and every device that is signed in. Sign out one, all
  others or everywhere (`GET /api/profile/sessions`, `DELETE …/sessions/:id`, `POST …/revoke-others`, `…/revoke-all`). Login
  history is deleted automatically after 90 days.
- Download your data as JSON (`POST /api/profile/export`) and see what you agreed to and when (`GET /api/profile/privacy`).
  The file has what this server knows; each portal exports its own records.
- Delete your account, when the super-admin allows it (`POST`, `DELETE /api/profile/deletion`). It keeps working while it
  waits, and you can take the request back. The only owner of an organization has to hand it over first.

### Events about accounts

| Event | Data | When |
| --- | --- | --- |
| `superadmin.sessions.revoked` | `{ user, email, session, except, before }` | Someone was signed out: one `session`, or all but `except`, of the tokens made `before` then. The SSO token has the session as `sid` |
| `superadmin.member.seen` | `{ org, email, day }` | Someone got or renewed a portal sign-in: once a day for each of their organizations, only the day |
| `superadmin.member.email-changed` | `{ org, from, to }` | After `superadmin.member.upserted` for the new address and before `.removed` for the old one |

## Integrations

Rules: [Integrations and Environments](../../standards/INTEGRATIONS.md).

The page has two panes. On the left, vertical tabs list the **groups** with the number of active integrations in each, after an **In use** overview (every slot, the integration it uses, or what is missing). On the right, groups with several **slots** (sub-categories) have horizontal sub-tabs; each slot shows its summary, what it uses ("In use: Postal", "Default is off" or "Nothing set up") and a card per integration: brand, **Active** switch, **Default** (or **Make default**), status per environment, **Configure**, **Test connection**, and a ⋯ menu with **Test history** and **Download settings**. The search box searches every group at once. Under 900 px the group tabs scroll horizontally. The same view appears at two levels:

- **Global** (sidebar → Integrations): shared accounts and the default settings every app can inherit.
- **App** (project → Integrations tab): which services this app uses, and for each one **Use global settings** or **Customize for this app**. In a customized integration, blank fields inherit the global value.

The taxonomy is `GROUPS` in `server/catalog/groups.ts` (shared with the Integrations portal in `core/platform`); each definition names its `slot`. Empty slots and groups are hidden.

| Group | Slots and integrations | Environments |
| --- | --- | --- |
| Storage | Storage: Bunny Storage, ImageKit, Cloudinary, S3-compatible (AWS S3, R2, Spaces, B2, Wasabi, MinIO) | Staging and production |
| Mobile stores | App Store: App Store Connect · Google Play: Google Play Console · App builds: Expo (EAS, legacy: apps build with Gradle, Xcode and fastlane in GitHub Actions) | Shared (global only) |
| Code | Code hosting: GitHub, GitLab, Bitbucket | Shared (global only) |
| Communications | Team chat: Slack, Discord, Telegram (shared, global only) · Email: Postal, SMTP, Gmail (app password), SendGrid, Resend, Mailgun, Brevo, Postmark · SMS: MSG91, Twilio SMS, Fast2SMS · WhatsApp: AiSensy, Wapi, WhatsApp Cloud API (Meta), WATI · Calls: Vobiz, Twilio Voice, Exotel | Staging and production (chat: shared) |
| Maps | Maps: Google Maps Platform, Mapbox, MapTiler, HERE, TomTom | Staging and production |
| Social media | Facebook, Instagram, Threads, LinkedIn, YouTube, X (one slot each) | Staging and production |
| Domain control | Domains and DNS: Cloudflare, Hostinger, GoDaddy, DigitalOcean | Shared (Hostinger, GoDaddy and DigitalOcean: global only) |
| Analytics | Analytics: Google Analytics 4, Mixpanel, PostHog, Amplitude, Microsoft Clarity, Plausible | Staging and production |
| AI | AI models: OpenAI, Anthropic (Claude, default model `claude-opus-5-5`, through `@anthropic-ai/sdk`), Google Gemini, DeepSeek, Mistral AI, Groq, xAI, OpenRouter | Staging and production |
| Infrastructure | Database: MongoDB · Server: SSH deploy · DNS configuration | Staging and production |

### Default and Active

- **Active** is the on/off switch. **Default** is one integration per slot and scope (global, or one app): the integration **in use** is the default when it is also active.
- **Make default** also turns the integration on and clears the other defaults of the slot. Turning on an integration in a slot that has no default makes it the default. Turning the default off keeps it the default, so nothing in the slot is used ("Default is off") until it is turned on again.
- On start the portal repairs old data: a slot with active integrations but no default gets the oldest one; where several are default, only the oldest stays.
- Apps receive `<SLOT>_PROVIDER=<id>` for the storage, email, SMS, WhatsApp, calls, maps, analytics and AI slots (for example `EMAIL_PROVIDER=postal`, `AI_PROVIDER=anthropic`) in the environment summary, `server/.env.*` and the GitHub environments, so app code picks its client without guessing.
- API: `PUT /api/integrations/:id/default` (and `/api/projects/:id/integrations/:id/default`) returns every integration of the scope; `GET …/integrations/in-use` lists each slot with the integration in use.

### Test logs

Every connection test run is kept for 180 days (collection `integrationTests`, with a TTL index): scope, integration, environment, result, message, duration and who ran it. **Test history** on a card shows one integration; **Test logs** in the toolbar shows every run (globally: of every scope, up to 1,000), each downloadable as CSV or JSON. API: `GET …/integrations/:id/tests?limit=`, `GET …/integrations/tests?limit=`.

### Download and upload

**Download all** (or **Download settings** on one card) saves a JSON file (`format: dashapp.superadmin.integrations`, version 1) with each integration's values, whether it is active and the default, the app mode, and which secrets are saved. Without a passphrase the file never contains secrets. With a passphrase (12 characters or more) each environment's secrets are sealed with AES-256-GCM under a key derived with scrypt (N 2^15, r 8, p 1); the integration and environment are bound in as additional data, so a sealed block cannot be moved.

**Upload** shows the file's contents first and asks for the passphrase when its secrets are sealed. The server validates the whole file (format, scope, known integrations, every field, the passphrase) before writing anything, then applies it like saving each environment by hand: sealed secrets replace saved ones, otherwise saved secrets are kept, and defaults follow the rules above. An integration that would lack a required secret is skipped and reported. API: `POST …/integrations/export { ids?, passphrase? }`, `POST …/integrations/import { file, passphrase? }`.

### Integration requests

Members of an organization ask for a provider in their Integrations portal. That portal publishes `integrations.requests.created|updated|deleted` on `dashapp.events`; the `superadmin` queue is bound to those keys, checks each envelope (type equals the routing key, source `integrations`, a valid organization slug and record id; anything else goes to `superadmin.dead`) and stores it in `integrationRequests`. A late or replayed event never overwrites a newer one, and a portal update older than the super-admin's answer keeps the answer.

**Integration requests** (sidebar, with a badge counting requests still `requested`) lists them newest first with the organization, integration, group, requester, date and status, filtered by status. Answering sets the status (`requested`, `planned`, `in-progress`, `added`, `declined`) and a response, and publishes `superadmin.integration-request.updated` (`data: { id, status, response }`) to the organization's portal. **Add request** notes one down directly (no organization, no event). API (platform admins): `GET /api/platform/integration-requests`, `GET …/summary`, `POST /api/platform/integration-requests`, `PUT /api/platform/integration-requests/:id`.

- Secrets are encrypted with AES-256-GCM (key in `data/secret.key`) and never sent back to the browser; only a hint is shown. Leave a secret blank to keep it.
- Connection tests are read-only where the provider allows (list one file, model, domain or template; read the account). Storage tests can also upload a tiny `dashapp-portal-test/connection-test.txt` and show its public URL; email tests send a test email only when a recipient is entered. Where a provider has no read-only check (Wapi; Mixpanel, Amplitude, Clarity and Plausible without their management credential) the result is a **warning**. MSG91 can only be fully verified with a live OTP to a test number (its balance check returns 0 for invalid keys too), and AiSensy only with a live message, so both show **warning** until then. The Postal test checks the API key and, if set, logs in over SMTP with STARTTLS or TLS; it never sends credentials over an unencrypted connection.
- MongoDB is always included in new apps (required by the database standard); its test connects and pings the database. Server (SSH deploy) values are marked deployment-only: they are synced to the GitHub environments but never written to `server/.env.*`.
- To add a service, add a definition to `server/catalog/` (slot, fields, environment variable names, scopes) and, optionally, a tester in `server/testers.ts` (HTTP clients live in `server/clients/`). The forms, validation, `.env` export and GitHub sync follow automatically; a new kind of field also needs its check in `src/forms/integration.ts`.

### App environments and DNS

The app's Integrations tab also shows:

- **Environments**: the variables and secret names each environment receives from the enabled integrations, any missing required values, **Write server/.env.staging** / **.env.production** for local development, and **Sync to GitHub environments** (creates the `staging` and `production` environments in the app repository and sets their secrets and variables). Public values are also exported as `EXPO_PUBLIC_*` (a legacy prefix); the release workflow passes them to the Kotlin Multiplatform mobile build as `PUBLIC_*` values, which BuildKonfig compiles into the app.
- **DNS** (when DNS is enabled): **Check records** compares the app and API hosts and additional records with Cloudflare; **Apply** creates or updates them (never deletes). Production changes require typing the app name.

### Creating an app

**Create app** is a wizard: Basics (name, agent, Slack channel) → Domains (staging and production hosts suggested from the global root domain, single-level so Cloudflare's free certificate covers them) → Integrations (Postal and MongoDB are always included) → Review. To build an app folder you already prepared (`apps/<folder>/app.md`, see [skills/create-app/README.md](../create-app/README.md)), use the folder name as the app name; the skill builds in that folder. The portal saves the app's integrations, domains and release settings, and passes the identifiers and environment variable names to the create-app skill.

## Release and analytics (per app)

A project's **Release** tab holds that app's iOS bundle ID, Android package, GitHub repository (the shared repository, from this checkout's `origin` remote), release branch and Slack channel (identifier defaults come from the GitHub prefix).

- **Sync secrets to GitHub** sets the shared store, Expo (unused by the current release workflow) and Slack credentials as repository secrets and variables, and the app's identifiers in its `<slug>-staging` and `<slug>-production` environments, using the GitHub CLI. Publishing does this automatically. The portal does not sync the Android upload key or the fastlane match values yet; add them once as repository secrets and variables per [Mobile builds, CI and releases](../../standards/Build.md).
- **Push to test** starts `apps-release.yml` for this app (Android built with Gradle and iOS with Xcode, uploaded with fastlane to Google Play internal testing and TestFlight). The Release tab still asks for the Expo integration before it enables its buttons, so keep an Expo token configured until the portal drops that check. **Release to production** asks for the project name and an Android rollout percentage, and waits for the `<slug>-production` environment approval.
- **Workflow runs** lists this app's release runs and the CI runs of its commits. **Store builds** shows live App Store Connect builds and versions, and Google Play tracks.

The Analytics portal's **Store downloads** section shows iOS downloads (App Store Connect daily sales reports, about two days behind) and Android installs, uninstalls and active devices (Play Console install reports), for 7, 30 or 90 days, as a chart or table. Each platform reports its own errors, so a missing setting on one platform does not hide the other.

When you create an app, you can pick its Slack channel; the portal saves the release settings and posts a message to that channel.

## Where apps are created

Every app is created in the repository's `apps/` folder (`apps/<slug>/`) and is committed to this same repository. The portal does not let you choose another location, and the create-app skill follows the same rule. The portal's file browser does not list files inside `apps/`.

## Prompts and publishing

- **Create app** asks what the app should do. The request is saved to `data/briefs/<run>.md` and only its path is passed to the agent, so free text never reaches the command line. The agent writes `docs/PLAN.md` against the standards, copies the request to `docs/prompts/`, and builds the app.
- A project's **Prompts** tab sends a change request to the `update-app` skill, which plans the change, updates code, tests and docs inside `apps/<slug>/` only, and records the prompt. Every run (the create run and each prompt) is listed with its request, status, publish result and log. One run per app at a time.
- **Auto publish** (on by default, **Configuration → Portal settings**): after a successful run the portal
  1. syncs the shared credentials and the app's `<slug>-staging` and `<slug>-production` values to GitHub (failures are logged and do not stop the push),
  2. stages only `apps/<slug>`, refuses files that look like secrets (`.env*` except `.env.example`, `.secrets/`, `.p8`, `.pem`, `.key`, keystores, service account JSON) and nested `.git` folders,
  3. commits with a Conventional Commit scoped to the app (`feat(<slug>): …`) and pushes the release branch (`staging` by default). Other changes in your checkout stay as they are.
- The checkout must be on the release branch, and `git push` must work without a prompt. If the branch differs or GitHub has newer commits, the run shows **Publish failed** with the fix; select **Publish** on the run after fixing it.
- `.github/workflows/apps-ci.yml` then checks the changed apps, and for apps whose `ui/` changed runs `apps-release.yml` to send test builds to Google Play internal testing and TestFlight. See [Mobile builds, CI and releases](../../standards/Build.md) for the one-time store setup each app needs.

## Deleting a project

Use the delete icon on **Projects** or **Delete** on a project's page:

- **Remove from the portal only** deletes the run log, release settings, app-level integration settings (including encrypted secrets) and the app's portal databases on the portal's MongoDB server, and keeps the folder. Databases on a custom MongoDB server are never dropped.
- **Also delete the project folder** permanently deletes the folder and all its files. It is available only for folders directly inside `apps/`, after you type the project name. Projects created elsewhere before this rule can only be removed from the list.
- A project whose create-app run is still in progress cannot be deleted; cancel the run first.

## Project configuration

Click a row on **Projects** to open that project's configuration:

- **Overview**: the app brief (status, production and staging domains, bundle ID and package, repository, how many variables, secrets and missing values each environment has), a **Records added per day** chart across all portals, one card per portal (headline numbers, integration health, 30-day activity), **Integration health** and featured portal charts, then the folders (`website/`, `ui/`, `server/`, `marketing/`, `docs/`) and enabled integrations.
- **Prompts**: change the app with a prompt and see every run (see [Prompts and publishing](#prompts-and-publishing)).
- **Integrations**: all of the app's services, environments and DNS (see above).
- **Release**: see above. Old `?tab=analytics` links open the Analytics portal.
- **Run log**: the live or saved create-app log.

## Portals (per app)

Every app has five portals at `/projects/<project id>/portal/<portal>`. The sidebar lists them while you are inside a project, and each section has its own URL (`?tab=<section>`).

| Portal | Path | What it holds |
| --- | --- | --- |
| CRM | `portal/crm` | Lead management: leads with stage, source, deal value, owner and follow-up date, as a table or a board by stage. KPIs: leads, open pipeline, won value, conversion rate, follow-ups due. |
| Tech | `portal/tech` | Environments, custom environment variables, Cloudflare, DNS, MongoDB and SSH integrations, DNS records, an infrastructure inventory and every portal database of the app. |
| Marketing | `portal/marketing` | Facebook, Instagram, Threads and LinkedIn, and a content calendar of posts per channel. |
| Communication | `portal/communication` | Postal, MSG91, AiSensy and Google Maps, and the email, SMS (DLT) and WhatsApp templates with their approval status. |
| Analytics | `portal/analytics` | Store downloads, Google Analytics 4 and the event tracking plan from the [analytics standard](../../standards/ANALYTICS.md). |

### Everything comes from the definition

Each portal is plain data in `server/portals/defs/` (shared by the server and the browser): its modules (record types with typed fields), KPIs, charts, integrations and sections. From it:

- the server creates each module's collection with MongoDB JSON Schema validation and indexes, validates every write with the same rules the form uses (`server/portals/recordValue.ts`), and computes KPIs and charts with aggregations in the viewer's time zone;
- the browser builds the navigation, tables (server-side search, filters, sorting, paging), boards, forms (MUI X date pickers), stat tiles and charts (with **Table** view and a written takeaway).

To add a portal, add a definition to `server/portals/defs/` and list it in `server/portals/registry.ts`; every app gets it, with no new routes or pages. New section kinds need a component in `src/components/portal/PortalSection.tsx`.

### Customizing a portal for one app

A portal's **Settings** apply to that app only:

- **Fields**: add up to 20 custom fields per module (text, number, amount, date, choice, tags, yes/no and more) and edit the options of built-in choice fields, such as CRM stages or lead sources. Custom choice fields get their own chart, and filterable ones get a filter and an index. Removing a field hides it; saved values stay in the records.
- **Database**: see below.

### One database per portal

Each portal of each app stores its records in its own MongoDB database on the portal's server, named `app_<slug>_<id prefix>_<portal>` (for example `app_pet_care_6c744c26_crm`), so apps and portals never share data. **Settings → Database → Change** can move a portal to a custom MongoDB server: the connection string is tested, stored encrypted and shown only as its host. Records are not copied when you switch. The Tech portal's **Databases** section lists every portal database of the app with record counts and size.

### Records

- Every record has `createdAt`, `updatedAt`, `createdBy`, `updatedBy` and a `version`. Saving an older version than the stored one fails with a message to reload (optimistic concurrency).
- **Delete** is a soft delete: turn on **Deleted** to see deleted records and restore them.
- Board cards move between columns with their **Move to** menu, so the board works by keyboard and screen reader.

### Custom environment variables

The Tech portal's **Variables** are added to the app's environments after the integration values (a variable with the same name replaces the integration value; a staging or production value replaces the "all environments" one). Values are stored encrypted and shown only as a hint. **Sensitive** variables become GitHub environment secrets; others become variables and appear in **Environments**, `server/.env.<environment>` and the GitHub sync.

Back up `data/secret.key`: without it, saved API keys cannot be decrypted and must be entered again.

## Dates

Date inputs use MUI X pickers with date-fns, and displayed dates use date-fns with the browser locale (English (India), Hindi or US English), in the [format and time zone](#profile) the person chose. Use `formatDay` for a calendar day: it does not move with the time zone.

## Layout

- The sidebar has three modes: **full**, **icon** and **closed**. Switch with the header button or `Ctrl+B`, or use the arrow at the bottom of the sidebar to switch between full and icon. The portal remembers your choice. On narrow screens the sidebar opens as an overlay.
- The **Create** dropdown in the header opens a new app, a new standard or the create-app skill.
- All corners are 4px or less, per the radius rule in [UI/UX](../../standards/UI_UX.md). The frosted panel on login pictures is the one exception.
- Sizes and spacing live in `src/theme.ts`: 16 px text, inputs of 48 px, buttons of 44 px, table rows of 52 px, 18 px inside cards on phones and 28 px on larger screens. Every page is a `Page` (`src/components/Page.tsx`) with a title, a short description and one of three widths, so change the density there and not on a page.

For UI development, run `npm run dev:server` and `npm run dev:web` in two terminals, then open http://localhost:5173.

## How create-app runs

The portal finds the agent CLI on `PATH` or in the newest VS Code extension (Claude Code or ChatGPT/Codex). You can set paths in **Configuration → Portal settings**. It then runs one of these commands, in `apps/` for a new app or in `apps/<slug>/` for a prompt:

| Agent | Command |
| --- | --- |
| Claude Code | `claude -p "/create-app <Name> (<identifiers>, brief <file>)" --permission-mode auto --output-format stream-json --verbose --add-dir <repo>` |
| Codex | `codex exec --sandbox workspace-write -c sandbox_workspace_write.network_access=true --add-dir <repo> -C <folder> "$create-app <Name> (…)"` |

Prompts use `/update-app <slug> (brief <file>)` the same way. Both skills must be linked into `~/.claude/skills/` and `~/.codex/skills/`. The Dashboard shows the link status and links them with one click, using junctions (no admin rights needed).

A run counts as **Created** only if the agent exits successfully and the project folder exists. With Auto publish on, the run stays in progress until publishing finishes. Portal runs cannot ask for approval, so create-app stops after building and verifying the app; run `/create-app <slug> marketing` once you have approved it.

When create-app runs from the command line, it asks the portal what the app needs:

```sh
npm run app:context -- <folder>                  # integrations, variable names, missing values (no secret values)
npm run app:context -- <folder> --write          # also writes apps/<folder>/server/.env.staging
npm run app:context -- <folder> --env production
```

It reads the portal's data and changes nothing in the portal. A folder the portal manages uses the app's own integration settings; any other folder gets the shared (global) values of every enabled app integration, plus the required ones.

## Security

- The server listens on `127.0.0.1` only and rejects requests with an unknown `Host` header, which blocks DNS rebinding.
- Write requests need the `x-portal-request` header and a local `Origin`, so other websites cannot call the API.
- The file API only opens `.md`, `.yml`, `.yaml` and `.json` files inside this repository. It excludes `node_modules`, build output, lockfiles and the portal itself.
- A save fails if the file changed after you opened it.
- Agent processes run with argument arrays and no shell. Project names allow only letters, numbers, spaces, dots, hyphens and underscores.

Runtime data (settings, project list, run logs) is stored in `core/portal/data/`, which Git ignores.

## Checks

```sh
npm run typecheck
npm test
npm run build
```

The server checks what it gets with Zod. The web forms use React Hook Form with Yup: their schemas are in `src/forms/`, and
`src/forms/parity.test.ts` gives both the same values and expects the same messages and results, so a rule that changes on one
side only fails there. What both sides need (limits, words, defaults) is in server files without Zod, which keeps Zod out
of the browser's bundle.

`npm test` runs the server tests, renders the sign-in pages to HTML, and fills in the forms in a page made by jsdom
(`src/testBrowser.ts`). The tests that need MongoDB (a
replica set) skip when none is running on port 27017 (`npm run db:start`). Each test file uses a new database of its own and
drops it.

| Variable | Purpose |
| --- | --- |
| `PORTAL_MONGODB_URI` | Another MongoDB for the tests, e.g. `mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true`. The database name in it is not used. |
| `PORTAL_TEST_DB_REQUIRED` | `1` (CI): the tests fail instead of skipping when MongoDB does not answer. |

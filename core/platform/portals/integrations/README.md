# Integrations portal

`integrations.dashapp.cloud`: the organization connects its WhatsApp, SMS, sign-in code, calling, email, Slack,
social and maps providers once, and every portal sends through them. Credentials are encrypted at rest
(`vault.rs`); the provider list and its connect forms come from `providers.json`.

## How sending works

A portal saves a request record with status `queued`. Integrations listens for these (`dispatch.rs`):

| Request | Channel | Connection picked |
| --- | --- | --- |
| `<portal>.messages` (communications, workflows, agents) | email, sms, whatsapp | The connection kept for the asking portal, else the slot's default. |
| `workflows.messages` with `channel: slack` | slack | The Slack connection; the message's `recipient` is the channel. |
| `communications.slack-messages` | slack | The Slack connection; the message's channel, else the connection's default channel. `title` and `link` make it an alert: in Slack a header and an **Open** button, elsewhere lines of text. |
| `communications.otp-logs` | otp, else sms, whatsapp or email | The MSG91 OTP connection for a phone when there is one, else the ordinary connection of the channel with a code made here (`codes.rs`, below). WhatsApp needs the approved template named in the request. |
| `crm.calls` | call | A calling connection: the agent's phone rings first, then the customer. It is recorded when the connection's **Record calls** is yes (Twilio, Plivo, Vobiz, Exotel); tell people that it is. |
| `marketing.posts` | post | The connection of the post's network. |
| `marketing.customer-notifications` | push | App push (`fcm`) for device tokens, Browser push (`web-push`) for browser subscriptions. |
| `marketing.post-removals` | post | The connection that published the post. |
| `marketing.social-requests` | social | The connection it names. |
| `communications.provider-requests` | per provider | What a person waits for at a provider (`asks.rs`): `slack.*` on the Slack connection (`slack_work.rs`), `whatsapp.*` on the WhatsApp connections (`whatsapp_work.rs`: how they stand, what became of messages, reading templates, sending one for approval, deleting one), `mailbox.*` on the mailboxes (`mailbox_work.rs`; `mailbox.warmup-*` in `warmup.rs`, see Email warm-up). Only connections shared with every portal or with Communications. Done once, answered with `integrations.provider-answers.created`. |
| `<portal>.ai-requests` | ai | The model chosen for the kind of question, else the default AI connection usable by the portal (OpenAI, Claude, Gemini and the others in `ai.rs`). With `values.ask` (`prompt`, `model`, `images`) a person picked the model, which must be one the connection offers, or sent pictures along. |
| `<portal>.lookup-requests` | lookup | The default connection of the kind's slot usable by the portal (`lookups.rs`, `services.rs`). |
| `<portal>.shipping-requests` | shipping | The default courier connection usable by the portal (`shipping.rs`). |
| `<portal>.payment-requests` | payment | A page to pay on: the default gateway usable by the portal. A refund: the gateway the payment came through, else the default one. A payout or an account check: the default payout connection (`payments.rs`). |

An AI request is answered with the event `integrations.ai-answers.created` (the text, model and tokens, or why it
failed). The `deliveries` record keeps the feature, model, tokens and outcome, never the prompt or the answer. Answers
run outside the event loop, a few at a time, so a slow model does not hold up email or WhatsApp.

A lookup is answered the same way, with `integrations.lookup-answers.created`: every provider's answer in one shape
(`portal_engine::lookups`), or why it failed with the provider's HTTP status. Its delivery keeps who asked and how it
ended, never what was looked up. The kind `status` says which lookups the portal may use, and is not logged.

| Kind | `query` | `data` | Providers |
| --- | --- | --- | --- |
| `places`, `web`, `email` | words, or one address | see `portal_engine::lookups` | Serper, SerpApi; Reacher, ZeroBounce |
| `sign-in-options` | anything | `items: [{ provider, clientId }]`: the buttons to show; not logged | Google, Apple, Facebook sign-in |
| `sign-in-google`, `sign-in-apple`, `sign-in-facebook` | JSON `{ code, redirectUri, verifier }` from the provider's page | `{ provider, id, email, emailVerified, name, nonce }`; compare `nonce` with yours. Tokens stay here | the same |
| `transcript` | https address of a recording the provider can open | `{ text, language, seconds }` | Deepgram, ElevenLabs |
| `stock-photos`, `stock-videos`, `stock-music` | words | `items: [{ title, link, url, thumb, width, height, seconds, author, authorLink, license, source }]` | Pexels, Pixabay, Unsplash (photos); Jamendo (music) |
| `sign-in-truecaller` | `{ requestId }`, the number the page made up (16 to 64 characters); asked every few seconds | `{ status }` (`waiting`, `started`, `rejected`), then once `{ status: "done", provider, id, phone, name, email }` | Truecaller, Android browsers only (`truecaller.rs`) |
| `kyc-pan`, `kyc-gstin` | the number; for a PAN also JSON `{ number, name?, dateOfBirth? }` | `{ valid, name, tradeName, state, reason }`, and `nameMatches`, `birthDateMatches` for what was given | Surepass, Cashfree Secure ID, Sandbox |
| `kyc-aadhaar-otp` | the Aadhaar number, with the person's consent | `{ reference }`; they get a code on their phone | the same |
| `kyc-aadhaar` | `{ reference, code, name?, dateOfBirth? }` | `{ valid, name, birthDate, gender, address, reason }` and the comparisons | the same |

A number that is not written like a PAN or GSTIN is refused before anybody is paid. The number is in the asking portal's own
event, so ask only with the person's consent, and never store it there.

Every send writes a `deliveries` record whose `source` is the request; the requesting portal's reactions copy the
result back. `deliveries` is `"writes": "extension"`: only the dispatcher writes it, the generic records API and MCP
answer 403 to writes, so the delivery log cannot be forged. Providers that send one thing only (`msg91-otp`) are never picked for a plain message of their category.

### One-time codes (`codes.rs`)

`communications.otp-logs` (status queued) asks to prove that a number or address is somebody's. The code is made here (random
digits) and goes out by the organization's email, SMS or WhatsApp connection; a phone goes through its MSG91 OTP connection
instead when it has one, which makes and checks the code itself. The person types it on this portal's public page `/s/<token>`
(`PublicCode.tsx`, no sign-in); its address is the `link` of the delivery.

- Kept is an HMAC of the code under a key made from `INTEGRATIONS_KEY`, in `_codes`, until the request ends (a day at most). The
  code is in no event, record, log or answer, and is compared in constant time.
- The request's `rules` say how many digits, minutes, tries and resends and how long the wait is, within fixed limits. A try is
  counted before the code is compared. A newer code for the same person and purpose ends the older one.
- `returnUrl` must be a page of this platform.
- `integrations.otp-results.created` says how it stands, with the request as `source`: `{ status: sent | verified | failed | expired,
  tries, resends, by, why, at }`.

### What a message may carry

Every field is optional and read from the request record's values:

| Field | Channel | What it is |
| --- | --- | --- |
| `cc`, `bcc` | email | Addresses: a list, or text separated by commas or semicolons. |
| `replyTo` | email | One address; blank is the connection's own **Reply to**. |
| `attachments` | email | `[{"url": "…"}]`, the same as JSON text, or one address per line. Only https addresses of this platform's portals (`https://<portal>…/api/…`) are read, at most 10 files and 7 MB together; nothing else is fetched, redirects and private addresses are refused. |
| `unsubscribeUrl` | email | An https address; sent as `List-Unsubscribe` with one-click `List-Unsubscribe-Post`. It must answer a POST. |
| `template` | whatsapp, sms | The template's name or the provider's id. |
| `templateLanguage` | whatsapp | Its language; blank is the connection's own, then the one the template has. |
| `mediaUrl` | whatsapp | The picture, video or document on top of the template (or of a plain message). |
| `variables` | whatsapp | Values by name or number, as an object or JSON text. Without it, each line of `body` fills the next one. |
| `format` | post | `post`, `carousel`, `reel` or `story`. Blank is a post, or a carousel when there are several media and the network takes one. |
| `mediaUrls` | post | The pictures and videos in order, as a list, JSON text or one address per line. `mediaUrl` alone still works and leads when it is not in the list. |
| `firstComment` | post | Written under the post once it is out. |
| `altText` | post | What the first picture shows, at most 1,000 characters: Facebook, Instagram (not on a story or reel), Threads and LinkedIn take it; X and YouTube get no picture from here. |
| `collaborators` | post | Up to three Instagram user names the post is shared with, as a list or with commas; each has to accept in the app. Not for a story, and no other network: such a post fails before it is sent. |

What each network takes (`social.rs`); anything else fails with the reason before something is sent:

| Network | Formats | First comment | Delete |
| --- | --- | --- | --- |
| Facebook Page | post (text, picture, video), carousel of 2 to 10 pictures, reel, story | yes | yes |
| Instagram | post, carousel of 2 to 10, reel, story | yes | no: only in its app |
| Threads | post, carousel of 2 to 20 | yes, as a reply | yes |
| LinkedIn | post with a picture or a video, carousel of 2 to 20 pictures | yes | yes |
| X | post (text, one picture or video), carousel of 2 to 4 pictures, reel | yes, as a reply | yes |
| YouTube | a video, seen by whom the connection says (private at first) | no | yes |

Comments (Facebook, Instagram, Threads) and deleting (Threads, YouTube) need more permissions: set the connection's field
**Comment on posts** (or **Delete videos**) to yes and authorize again. Videos, carousels, reels and stories are published on
the side, as the network reads them for minutes. When only the first comment fails, the delivery is `published` and `error`
says so.

X takes files before the post, in pieces (pictures up to 5 MB, GIFs 15 MB, videos 512 MB; MP4 or MOV). It needs the `media`
permission: a connection made before this has to be authorized again, and until then a post with a picture or video fails
with that reason instead of going out without it.

**Instagram's two logins.** With the connection's **Login configuration ID** empty, Instagram's own login is used
(`graph.instagram.com`). Newer Meta apps offer only Unified login: with the ID filled, Authorize opens Facebook's dialog with that
configuration, the app's ID and secret are the Meta ones, the first account shared with it (or the one in **Instagram username**)
is connected, and every call goes to `graph.facebook.com`. Its system-user token is not refreshed here. Tried only against a
stand-in for Meta; webhooks and direct messages with it are the least certain.

**Which Page (`pages.rs`).** One sign-in at Facebook or LinkedIn may reach several Pages. The connection posts as the one in its
field Page ID, else the first; **Choose the Page** in its menu (or `social.pages` and `social.choose-page` below) changes it without
signing in again. A LinkedIn connection posts as the member who signs in, or as a company Page with **Post as** set to page: that
needs an app of its own with the Community Management API, whose permissions replace those of a member. Not tried on a live account.

### Taking a post down

`marketing.post-removals.created` with `{ "status": "queued", "post": "<id of the marketing.posts record>" }` deletes the post at
its network. The delivery becomes `removed` (the asking portal hears `integrations.deliveries.updated`), or stays `published` with
the reason in `error`; either way `integrations.post-removal-answers.created` says `{ status: completed|failed, post, error }`. A
post that is already gone counts as deleted, and it may be asked again after a failure.

Microsoft 365 lets no app set `List-Unsubscribe`: the email goes out without it, so keep a link in the text. Mailflare
takes no CC, BCC or files (such an email fails with that reason) and no reply-to or unsubscribe header. An HTML body goes out as HTML, except through Mailflare.

### Social accounts (`social_read.rs`, `social_sync.rs`, `social_work.rs`)

Switches of a connection say what it tells of; each asks for its own permissions, so press Authorize again after a change.

| Switch | Networks | What comes |
| --- | --- | --- |
| Read figures and comments | Facebook, Instagram, Threads, YouTube, X, a LinkedIn Page | Followers, the latest 25 posts with their figures, new comments |
| Direct messages | Facebook, Instagram | Chats: what people write and what is answered, also from Meta's own inbox |
| Mentions and tags | Facebook (with the Instagram account linked to the Page), Threads; X tells them with its replies | Posts that name or tag the account, and the top posts of a hashtag |
| Read ad spend | Facebook | Every ad of the first 5 ad accounts of who authorized (boosted posts among them), with spend, impressions, reach and clicks since it began |

Ad spend asks for `ads_read` and uses the person's own token, which Meta ends after about 60 days: authorize again then.

Accounts are read every 15 minutes (X every 6 hours, as it bills each read; **Read the account now** does it at once). The first time
the last seven days are read. LinkedIn opens neither figures nor comments of a member's profile to apps, so there only a company Page is read, and it does not say
who wrote a comment ("A LinkedIn member").
Facebook and Instagram also post news at once to the connection's address (**Receive comments and chats**): the signature is checked
with the app secret, a post without a right one is refused, and an entry about an account the organization does not have is left
alone. Reading and webhooks make the same event of the same comment or message, with an id that never changes.

| Event | Values (with `connection` and `network`) |
| --- | --- |
| `integrations.social-accounts.updated` | `name`, `handle`, `url`, `picture`, `followers`, `following`, `posts`, `label`, `status` (connected, reconnect, error, off), `error`, `can`, `webhooks`, `expiresAt`, `at`. Once a day, and when something changed |
| `integrations.social-posts.updated` | `posts`: `id`, `text`, `url`, `at`, `picture`, `likes`, `comments`, `shares`, `views`, `record` (the Marketing post it is, when it went out from here). Only the changed ones |
| `integrations.social-comments.created` | `comment`, `post`, `postText`, `postUrl`, `parent`, `text`, `author`, `authorId`, `url`, `at`. The account's own are not told |
| `integrations.social-messages.created` | `message`, `person`, `name`, `handle`, `picture`, `text`, `files` (`kind`, `url`), `out` (written by the account), `at` |
| `integrations.social-mentions.created` | `id`, `kind` (mention, tagged), `text`, `author`, `url`, `picture`, `likes`, `comments`, `at` |
| `integrations.social-ads.updated` | `ads`: `id`, `name`, `status`, `adAccount`, `currency`, `spend`, `impressions`, `reach`, `clicks`, `url`. When anything changed |

Marketing asks with `marketing.social-requests.created`: `{ "status": "queued", "kind", "connection", … }`. Kinds: `sync`; `reply`
(`target` comment, `post`, `text`); `hide`, `unhide` and `delete` (`target`; Threads and X only hide, YouTube refuses the
comment); `message` (`person`, `text`, `picture`, `late` for Meta's human agent tag); `private-reply` (`target`, `text`); and
`hashtag` (`tag`). Each request is done once. `integrations.social-answers.created` says `{ status, kind, connection, reference,
found, error }`, with the request as `source`. A request older than ten minutes is not sent any more, and none is tried twice.

### Sent once, tried again

Each request is claimed (`_sends`, kept 4 days) before its provider is called, so a repeated event or a restart never
sends twice. When the provider surely took nothing (not reached, busy, "too many requests"), it is tried again after 1, 5,
15, 60 and 180 minutes (a sign-in code after 20 and 60 seconds, a call never). The delivery is `retrying` meanwhile, and
`cancelled` when the request was withdrawn. With no clear answer the provider may have taken it: the delivery fails,
says so, and is not repeated.

### Which model answers

The models of every AI connection are read once a day (`models.sync`) into the module `ai-models`, with price, size and end date.
Where the provider tells no price it comes from a public price list, and the organization may write its own. The page warns of
models above the organization's price limit, of retired ones, and of ones that end soon (alert kind `model-ending`).

A question may carry `task`: `chat`, `quick` or `reasoning`. Each kind has a model of its own under **AI models**, and patterns
of features (`crm.score.*`) that belong to it although the question names none. A question that names a `model` keeps it.

### AI calls that are stopped

The AI portal owns the switch of each feature and the allowances; `ai_limits.rs` hears them (`ai.features.*`, `ai.limits.*`,
`ai.limit-settings.*`, `ai.usage.created` and `.updated`) and keeps what it needs in `_ai_rules` and `_ai_spent`. Before a model is
asked, a call is refused when its feature is off or when its person, channel or portal used up the allowance of the day, week
or month, or when the monthly budget of the whole organization (`monthlyBudgetUsd`) is used up. The delivery then fails with the reason and `stoppedBy` (`feature` or `limit`), and the asking portal gets the same
in `integrations.ai-answers.created`. The default allowance counts only once the organization's limit settings were heard. A
prompt tried by hand on a connection is not limited. When this portal starts it asks for the rules (`platform.snapshot.requested`)
and the AI portal says them again, one `ai.rules.snapshot` per organization; a rule heard later than that snapshot stays. The diagnostics of an AI connection say what is known.

### Addresses people type

A server address, webhook or picture somebody enters is asked only if it is public: names that lead to this machine or a
private network are refused, also after a redirect, for HTTP and for SMTP (`http.rs`).

## Parcels

A portal that holds orders asks a courier with an event; it never sees the courier's keys. The connection is Shiprocket
(`shiprocket.rs`); another courier is one more adapter behind the same events.

**Ask**: `<portal>.shipping-requests.created`, with `status: "queued"`, a `kind` and the `order` (your number of it):

| `kind` | Also needed | Optional |
| --- | --- | --- |
| `rates` | `toPostcode`, `weightKg` | `fromPostcode` (else the pickup address), `lengthCm`, `widthCm`, `heightCm` (10 each), `cod`. For a return `back: true` and `fromPostcode` (the customer's); then `toPostcode` may be left out |
| `book` | `order`, `weightKg`, `to` `{ name, phone, email, line1, line2, city, state, postcode, country }`, `items` `[{ name, sku, hsn, quantity, price, tax }]` | `value` (else the sum of the items), the sizes, `cod` (what is collected at the door), `orderDate`, `courier` (an id from the rates), `pickup` (the name of the pickup address) |
| `book-return` | `order` (a number of its own, not the one of the parcel that went out), `weightKg`, `from` (the customer, with the same parts as `to`), `items` | `value`, the sizes, `orderDate`, `courier`, `pickup` (the registered address it comes back to). Nothing is paid at the door |
| `pickup` | `pickup` (the name to give it), `name`, `phone`, `line1`, `city`, `state`, `postcode` (no `order`) | `email`, `line2`, `country` |
| `cancel`, `label`, `track` | `order` (of a parcel or of a return) | |
| `retry`, `return` | `order` | `note`, `date`: only for a parcel with the status `failed-delivery` |

`to`, `from` and `items` may be objects or JSON text. A request older than 15 minutes is refused, not carried out.

**Answer**: `integrations.shipping-answers.created`, whose `source` is `<portal>.shipping-requests:<id>`:
`{ kind, status: "completed"|"failed", order, data, error }`.

- `rates`: `{ currency, fromPostcode, toPostcode, rates: [{ courier, name, price, days, cod, recommended }] }`
- `pickup`: `{ status: "ready"|"waiting", note }`. `waiting`: the courier checks the address first; ask the same again later, it is
  registered once. The courier cannot change an address, so a name it has for another one is refused: give a new name
- the others, `book-return` too: the parcel `{ shipment, order, status, statusText, courier, awb, trackingUrl, labelUrl, pickupAt, eta, price, currency,
  deliveredAt, error }`, and for `track` also `steps`

**News**: every parcel is a record of `shipments` whose `source` is the booking request. It is asked about every three hours until it
is delivered, returned, lost or cancelled (at most 45 days); each change is `integrations.shipments.updated`. `status` is one of
`created`, `booked`, `picked-up`, `in-transit`, `out-for-delivery`, `failed-delivery`, `delivered`, `returning`, `returned`, `lost`,
`cancelled`; old news never sets it back. `direction` is `out`, or `return` for a parcel that comes from the customer: there
`delivered` means that it is back at the shop.

An order is booked once, however often it is asked; a booking that broke off goes on from where it was. After a cancel the same
order can be booked again. A parcel that was picked up cannot be cancelled. The customer's name, phone and address go to the
courier and are not kept here. Shiprocket counts in rupees: `currency` says so, so compare it with the organization's own.

## Payments

Gateways (Razorpay, Stripe, PayPal) and bank payouts (RazorpayX) sit behind one trait (`gateway.rs`); a new one is one more adapter.
Amounts are whole numbers of the currency's smallest unit, and a fee includes its tax.

**Ask**: `<portal>.payment-requests.created` with `status: "queued"`, a `kind`, your own `requestId` and a `reference` you get back:

| `kind` | Needs | Answer |
| --- | --- | --- |
| `refund` | `paymentId` (the gateway's), `amount`, `currency` | `integrations.refunds.updated`: `processing`, `refunded`, `failed` |
| `checkout` | `amount`, `currency`, `title`, `returnUrl` (https), `expiresAt`; `name`, `email` and `phone` if you have them | `integrations.checkouts.updated`: `processing`, `open` (with the `url` to pay on), `failed`, `expired`, `ended`; then `integrations.payments.updated` |
| `checkout-end` | the `requestId` of the checkout | Closes the page: `integrations.checkouts.updated` with `ended`, unless it was paid. Asked while the page is still being opened, it is closed as soon as it is there; a close the gateway did not take is tried again |
| `payout` | `account` (sealed), `amount`, `currency`, `purpose` (`salary`, `refund` or `payout`) | `integrations.payouts.updated`: `processing`, `paid`, `failed`, `reversed` |
| `account-check` | `account` (sealed) | `integrations.account-checks.updated`: `processing`, `verified`, `failed`, with `registeredName` and `last4` |
| `status` (any portal) | `paymentId` | `integrations.payment-answers.created`: `payment` is what the gateway says now, or null when it does not know it |

The answers carry the `source` of the request. Finance may ask for all of it. Another portal (Ecomm does) may open checkouts and refund only what was paid on a page of its own; everything else of it is refused.

A checkout is a page at the gateway (a Payment Link of Razorpay, a Checkout Session of Stripe, an order of PayPal), so no card ever reaches DashApp. It opens on the default
gateway connection the portal may use. Asked again with the same `requestId`, the gateway is asked how it stands now and the answer told again; a second page is never made.

- **Once.** One `requestId` is sent one time. It is kept as a claim, which is turned from "new" to "sent" before the gateway is
  called, and its number is the gateway's idempotency key. The same request again only tells how the first one stands.
- **No clear answer** (a timeout, a 5xx) stays `processing`. The gateway is asked what it knows by our number: after 5 minutes,
  then hourly, then daily. One it does not know after 15 minutes is `failed`. Nothing is sent a second time.
- **Never sent.** A `failed` with `sent: false` did not leave the server: nothing is connected, the account could not be read, or
  the amount is missing.
- **Accounts stay sealed.** `account` is JSON `{ method, holder, number, code, upi, name, email }`, sealed with `PAYOUT_TRANSIT_KEY` (32 bytes in
  base64, the same for Finance and Integrations) for `<org>|payout|<requestId>`. It is opened for the one call and is in no log or
  event. Without that key payouts and account checks are refused; refunds and payment news work.
- **News never goes back.** An event of the gateway is told once (by its id), and one older than what is known changes nothing.

**Payment news** goes to every portal as `integrations.payments.updated`: `provider`, `providerPaymentId`, `providerOrderId`, `reference`,
`status` (`authorised`, `captured`, `failed`), `amount`, `currency`, `fee`, `tax`, `method`, `bankReference`, `error`, `occurredAt`. The
`reference` is what the shop put into the notes (Razorpay) or metadata (Stripe) of the order.

**Settlements** are read once a day, and soon after a gateway says that it paid out: `integrations.settlements.created` with
`settlementId`, `payments` (`{ providerPaymentId, amount, fee, tax }`), `refunds`, `total`, `currency`, `bankReference`, `settledAt`. More than
1000 payments come in several events (`part` of `parts`).

PayPal (`paypal.rs`) posts nothing here: an open page is asked about every minute and when the payer comes back. The payer agrees at
PayPal and the money moves when the order is captured here, so a closed page takes nothing. A payment PayPal holds for a review is
told once it is through. Refunds made in PayPal itself and what it pays to the bank are not read.

Stripe and PayPal pay nobody else out, so payouts need RazorpayX, which sends rupees to Indian accounts and UPI ids only. A key that starts
with `rzp_test_` or `sk_test_` moves no real money; the test of the connection says which it is.

## Incoming email

With **Read incoming email** on, the inbox of a Gmail, Microsoft 365 or SMTP connection is read every two minutes (`mailbox.rs`), and
each new mail is one `integrations.inbound-emails.created`. Its id stays the same however often the mail is read. Values:
`channel` (`email`), `connection`, `mailbox`, `from`, `name`, `to`, `cc`, `replyTo`, `subject`, `text` (at most 20,000 characters; `cut` says
whether it was longer), `messageId`, `threadId`, `inReplyTo`, `references`, `automated` (a newsletter, bounce or auto-reply: never
answer one by itself), `attachments` (`name`, `type`, `size`; not their content) and `at`.

With **yes, and sort it** (Gmail and Microsoft 365) the sign-in also asks to change mail (`gmail.modify`, `Mail.ReadWrite`), and
the CRM's Mail page can star, archive and bin it. The page asks `webmail.accounts`, `webmail.threads`, `webmail.thread`,
`webmail.file` and `webmail.change` (`webmail.rs`); with only **yes** it reads. `webmail.senders` lists the email
connections one email may go through; a message names the one picked in `connection`. Nothing of it is kept here.

Nothing in the mailbox is changed, and no mail is kept here. Mails that were there before, that the mailbox sent itself, and
drafts, spam and trash are not told. An SMTP connection is read over IMAP
(`imap.rs`): the IMAP host with TLS from the start (port 993), and the same user name and password. The inbox is opened read only
(`EXAMINE`, `BODY.PEEK`), the first megabyte of a mail is read, and `threadId` is the id of the mail that began the exchange. Testing
the connection signs in there too.

SMTP connections with an IMAP host are among the mailboxes Communications shows, to read and to stop; their password is changed here.

Communications shows and manages the mailboxes it may use (`mailbox.accounts`, `connect`, `add`, `read`, `stop`, `disconnect`). It gets
the address of the provider's sign-in page and never a token. The sign-in is the same as **Authorize**: a state that works once and
only for who started it, with PKCE; the browser goes back to Communications when it began there. Reading is switched on only
after the consent. `add` makes a connection through the developer app of another one and refuses an account that is there already.
Disconnecting gives Google's access back, deletes the tokens, and deletes a connection that was added from Communications.

A member's own mailbox (`mailbox_own.rs`, `mailbox.own-accounts`, `-add`, `-connect`, `-usual`, `-test`, `-disconnect`) is a
connection in the slot `personal` with an `owner`. It asks for sending only. No list, health check, default or grant of this portal
shows or uses it; an email with `sendAs` goes through the usual mailbox of that person and fails with the reason when they have none.
Admin's `member.removed` disconnects the mailboxes of who left, `member.email-changed` keeps them.

Gmail's permission to read is a restricted one: Google wants the app verified before people outside its test users can agree.

## Email warm-up (`warmup.rs`)

Communications warms up mailboxes by sending mail between the organization's own mailboxes, finding where the receiver filed it and
rescuing it from spam. It asks six questions, `mailbox.warmup-*`, answered by `mailbox_work::run` through `warmup::run`. Tokens and passwords
never leave Integrations.

| Question | Arguments | Answer |
| --- | --- | --- |
| `warmup-senders` | none | `{items: [{id, name, address, provider}]}`: the email connections that work, are shared with Communications and send by a key (SMTP and the sending services) and have a From address |
| `warmup-send` | `connection`, `kind` (`gmail` or `smtp`), `from`, `to`, `subject`, `text` | `{id}` |
| `warmup-find` | `connection`, `query` (Gmail search; spam and the bin are searched too) | `{found: null or {id, threadId, labels, subject, messageId, references}}`; `labels` tell where it is (`INBOX`, `SPAM`, `CATEGORY_PROMOTIONS` …) |
| `warmup-rescue` | `connection`, `id`, `label` | `{label}`: the mail is put in the inbox and marked important and read, taken out of spam and out of the four tabs, and filed under `label` (made when it is not there) |
| `warmup-read` | `connection`, `id` | `{subject, text}`: the words of the mail (HTML turned into words), at most 20,000 characters |
| `warmup-reply` | `connection`, `from`, `to`, `subject`, `text`, `threadId`, `inReplyTo`, `references` | `{id}`: sent in the thread of the mail |

**Who may take part.** Gmail needs two things: the owner's **Email warm-up** setting (`warmup`, no or yes) on the connection, and Google's
permission to change mail (`gmail.modify`, which also covers reading, labelling, moving and sending), asked for as one more scope
when the owner presses **Authorize** with the setting on. Google keeps what was agreed earlier (`include_granted_scopes`), and the scope it
gave is kept in `account.scope` (Gmail only; no token). A connection with the setting on and no such permission is `reauthorize`: the
row shows **Warm-up: authorize again**, Needs attention says so, and the questions are refused with `Press Authorize again: …`. A connection
that was made before only reads and keeps working as it did. `view` of a connection gives `warmup: {on, granted}` and
`mailbox.accounts` gives `warmup` as `off`, `ready` or `reauthorize` (null for other providers). `mailbox.connect` and `mailbox.add` take
`warmup: true` (Gmail only) to ask for the permission at once.

**Guards.** Every question is about one connection of the organization that is shared with Communications (or with every portal), switched
on and connected; a connection of another organization is `not found`. The mail goes out only as the connection's own address and only to
an address of one of the organization's own connections that is shared with Communications, so warm-up cannot write to anybody else. A
subject, an id or a thread must be one clean line of the right length, and Gmail ids only letters, digits, `-` and `_`. A refusal by
Google for lack of permission (401 or 403) is told as `Press Authorize again: warm-up needs its own permission`; a rate limit is told as it is.
A renewed token is kept. Every call is written to the provider calls with the purpose (`Warm-up send`, `Warm-up find` …), without a secret.

**Taking it back.** `POST /connections/{id}/warmup/revoke` (managers) and the MCP tool `revoke_warmup_access` (asks for a confirmation) give
Google's access back, delete the tokens, and switch warm-up and reading off; a connection that was added from Communications is deleted. Google
cannot take back one permission only, so the owner presses **Authorize** again to read as before. Disconnecting does the same.

## Delivery reports and incoming messages

`POST /api/inbound/{connection}/{token}` takes both. The address is under More → **Receive messages and reports** (or
**Receive reports**, for a gateway **Receive payment news**) of a connection; Twilio, Plivo, Vonage and Exotel are told it with every message, so nothing is set up there.

| Providers | Reports | Signature |
| --- | --- | --- |
| Meta, WAPI | sent, delivered, read, failed | `X-Hub-Signature-256` with the app secret |
| WATI, Gupshup | sent, delivered, read, failed | None: the secret in the address |
| Interakt, AiSensy | sent, delivered, read, failed | HMAC with the webhook secret |
| Twilio, Plivo (SMS), Vonage | delivered, failed | The provider's own, with the auth token or signature secret |
| MSG91, Exotel, Plivo (calls) | delivered, failed; how a call ended | None: the secret in the address |
| SendGrid, Resend, Mailgun, Postal | delivered, opened (read), bounced, dropped | The provider's own key |
| Postmark, Brevo | delivered, opened (read), bounced | None: the secret in the address |
| Razorpay, RazorpayX | payments, refunds, payouts, settlements | `X-Razorpay-Signature` with the webhook secret; posts older than 26 hours are refused (it tries again for a day) |
| Stripe | payments, refunds, payouts | `Stripe-Signature` with the signing secret, at most 5 minutes old |

A gateway's post is refused when its connection has no webhook secret.

A WhatsApp delivery names what it is billed as in `category`: `marketing`, `utility`, `authentication` or `service`. It is the kind of
its template, `service` without one, else the `category` the portal gave; what Meta's report says wins. Empty: not known.

Signatures are compared in constant time; a wrong one is refused with 403. Posts are limited to 256 KB and to a number
per minute and address. A report finds its delivery by the provider's message id and changes it like a "sent" does, so
the asking portal hears `integrations.deliveries.updated` with `status`, `error`, `deliveredAt`, `readAt`,
`provider` and `reference`, and `source` naming its record. Statuses only move forward (sent, delivered, read; failed
is final); a report that comes before its delivery waits for it up to 2 days.

Every post is logged (`_webhooks`, 14 days) with shortened numbers and no text. Its body is kept sealed for 72 hours, only
to read it again (**Read again**, `replay_webhook_post`). Requests to providers are logged too (14 days), without keys,
numbers, queries or bodies.

A report can get lost. Every 30 minutes the messages and calls that are still "sent" or "started" are asked about at Twilio,
Plivo (SMS), Exotel and Resend, once after two hours and once after a day (`reconcile.rs`); **Ask what was delivered** does it now.
AiSensy is asked too (`aisensy.rs`): it knows only who of a campaign got or read a message, so one is found by campaign (the
delivery's `template`), number and time. Meta, Gupshup, WATI and Interakt have no way to ask later; there only the webhook tells.

## Work through a connection (DNS, Slack channels, storage, analytics, data, MCP servers, Vobiz)

Other portals never see a key. They ask with a record of their own module `connection-requests` (fields `status`, `kind`,
`connection`, `args`, written by the portal) and hear the answer. The same work is done by this portal's pages, the routes
`POST /api/o/{org}/connections/{id}/run` (owners, admins and the members named for the group) and the MCP tools below.

**Ask**: `<portal>.connection-requests.created` with `values: { status: "queued", kind, connection?, args }`. `connection` is the id of a
connection; without it the default of the kind's slot that the portal may use (DNS: Domain control, `storage.*`: File storage,
`analytics.*`: Analytics, `slack.*`: Team chat). The media kinds take the connection the portal keeps for them, else the default among the
connections whose provider makes that thing (an OpenAI connection in AI, ElevenLabs, Deepgram or Sarvam in Speech). Speech, pictures and
transcripts take longer than 35 seconds at times: the request must be fresh when it is heard, the work itself may take minutes. `args` is an object or JSON text. A request older than 35 seconds is not done.

**Answer**: `integrations.connection-answers.created`, `source` is `<portal>.connection-requests:<id>`, marked secret (only the asker hears it),
values `{ kind, status: "completed" | "failed", data, error }`. Each request is done once, however often its event comes.

| `kind` | `args` | `data` |
| --- | --- | --- |
| `slack.channels` (lookup `integrations.slack.channels`) | none | `{ team, defaultChannel, channels: [{ id, name, private, member }], more }`, kept 60 seconds per connection |
| `dns.domains` | none | `{ domains: [{ id, name }] }`, the domains this connection reaches (Cloudflare, GoDaddy, DigitalOcean) |
| `dns.records` | `{ domain }` | `{ domain, records: [{ id, type, name, content, ttl, proxied, priority }] }` |
| `dns.save` | `{ domain, record: { id?, type, name, content, ttl?, proxied?, priority? }, dryRun? }` | `{ domain, record }`; with `dryRun: true` nothing is changed and `data` is `{ dryRun: true, action: "create" or "update", before, after }` |
| `dns.delete` | `{ domain, id, dryRun? }` | `{ domain, deleted: true }`; with `dryRun` `{ dryRun: true, action: "delete", before }` |
| `storage.upload` | `{ fileId, folder? }` (a file of the organization's files) | `{ url, path }` |
| `analytics.track` | `{ name, params?, clientId? }` | `{ sent: true }` (Google Analytics, Mixpanel, PostHog, Amplitude) |
| `mcp.tools`, `mcp.call` | `{}`; `{ tool, arguments }` | the tools with what each may do (`read`, `write`, `destructive`); a call's text, marked `untrusted` |
| `data.databases`, `data.collections`, `data.find` | `{}`; `{ database }`; `{ database, collection, filter, limit }` | MongoDB reads only |
| `vobiz.apps`, `vobiz.numbers`, `vobiz.app-save`, `vobiz.attach`, `vobiz.detach` | see `vobiz.rs` | Vobiz applications and numbers; changes need `confirm: true` |
| `vobiz.browser-setup` | `{ confirm: true }` | Makes the Vobiz application browser calls go through (`dashapp-browser`, or puts its answer address right) and names it on the connection; the button on the Calling page |
| `call.connections`, `call.end` (`live_calls.rs`) | `{}`; `{ record }` (the asking portal's `calls` record) | `{ connections: [{ id, name, provider, from, recording, isDefault, browser, hangup, phases }] }`; `{ ended, already? }`: hangs up both lines at Twilio, Plivo or Vobiz through the connection the call went out by. Exotel cannot, and says so |
| `vobiz.browser-token`, `vobiz.presence` (`vobiz.rs`) | `{}`; `{ platform: web \| android \| ios, registered, error? }` | `{ token, identity, expiresAt, callerId }`: a Vobiz calling token of 4 hours, outgoing calls only, through the connection's **Browser calling application**, for the member who asks (their calling setting must be on); presence saves whether their browser or phone is registered |
| `voice-agent.call`, `voice-agent.result` (`voice_agent.rs`) | `{ to, instructions, firstMessage?, language?, reference?, steps? }`; `{ id }` | `{ id, status }`; `{ id, status (queued, ringing, in-progress, completed, no-answer, busy, failed), seconds, cost, currency, recordingUrl, transcript, error }`: an AI voice agent (Vapi) calls from the connection's phone number with the given instructions. `steps` (`{ url, tools }`) are functions it may run while it talks: Vapi posts them to that https address of the asking portal |
| `voice-agent.answer`, `voice-agent.answered` (`voice_agent.rs`) | `{ on, instructions, firstMessage?, language?, assistant? }`; `{ since }` | `{ assistant, number }`: puts an assistant on the connection's number so it picks up calls, or takes it off; `{ calls }`: the calls it took since then that are over, as `voice-agent.result` answers them, with `from`, `at` and `endedAt` |
| `slack.post` | `{ channel, title, text, link }` | `{ link, reference }`: posted at once |
| `gmail.search`, `slack.history`, `github.repos`, `github.issues`, `github.readme` | see `sources.rs` | what Intel reads |
| `github.workflow-dispatch` | `{ owner?, repo, workflow, ref, inputs? }` (`workflow` is the file name like `e2e.yml`; inputs are text, at most 25) | `{ dispatched: true, repository, workflow, ref }`: starts the workflow with the code connection's token. GitHub does not say which run it started, so the caller puts its own id in `inputs`. Written to the Deliveries as a "Setup change" |
| `drive.status`, `drive.files`, `drive.drives`, `drive.permissions` (`drive.rs`) | `{}`; `{ search?, kind?, folder?, drive?, pageToken? }`; `{}`; `{ file }` | the account, its space and access; a page of files (`{ files, nextPageToken, incomplete }`); the shared drives; who a file is shared with. Browsing beyond what the connection made needs its access `read` or `manage` |
| `drive.share`, `drive.unshare` | `{ file, type: user \| group \| domain \| anyone, role: reader \| commenter \| writer, email?, domain?, notify? }`; `{ file, permission }` | `{ permission }`; `{ removed }`: needs the access `manage`; written to the Deliveries as a "Setup change" |
| `social.pages`, `social.choose-page` (`pages.rs`) | `{}`; `{ page }`, the connection named | `{ pages: [{ id, name, chosen }] }`; `{ id, name }`: the Facebook or LinkedIn Page the connection posts as from now on; written to the Deliveries as a "Setup change" |
| `social.insights` (`social_insights.rs`) | `{ post }`, its id at the network, the connection named | `{ network, figures: [{ key, value }], days, countries, cities, regions, ages, sources, devices, audience, notes }`: what YouTube, Instagram, Facebook or a LinkedIn Page tells about one post. YouTube counts likes by country, Facebook minutes by region, Instagram the people of the whole account; `notes` says what is missing. Needs **Read figures and comments** and, for YouTube, the YouTube Analytics API in the Google project |
| `calendar.accounts`, `calendar.events` (`calendar.rs`) | `{}`; `{ from, to }` (RFC 3339) | `{ accounts: [{ id, name, account, by, problem }] }`: the connected calendars, whose account each is and what is wrong with it; `{ events: [{ id, title, start, end, link, organizer, people, guests }] }` of one calendar, without whole days, cancelled and declined events; each time of a repeating meeting is an event |
| `drive.fetch`, `drive.scan` | `{ file }`; `{ folder? }` | `{ file: { id, name, mime, size, data (base64) } }` for a picture, video, recording or PDF of at most 8 MB; `{ files, totalBytes, truncated, byKind, duplicates }` over at most 5,000 files, copies told by checksum and size |
| `drive.store` | `{ url, name, folder? }`, from Uploads only | `{ file, link, size }`: reads the file at an address of Uploads and puts it in the connection's folder (`folder` inside it), part by part, at most 14 minutes. The access `own` is enough; written to the Deliveries as a "Setup change" |
| `googlebusiness.locations`, `googlebusiness.reviews` (`google_business.rs`) | `{}`; `{ location, pageToken? }` | `{ locations: [{ location, name, address, city, placeId, reviewLink }] }` of the person who authorized; `{ reviews: [{ review, author, stars, text, at, changedAt, reply }], nextPageToken, average, total }`, 50 a page, the ones that changed last first |
| `googlebusiness.reply` | `{ review, text (at most 4096 bytes) }` | `{ review, text, at }`: the business's public answer; one that was there is replaced; written to the Deliveries as a "Setup change" |
| `appstore.readiness` (`app_stores.rs`) | `{ bundleId }` | `{ store, found, appId, name, versions, open, live, build, contact, ageRating, privacyUrl, locales, territories }`: where an app stands in App Store Connect |
| `appstore.availability-set` | `{ bundleId, all, territories? }` (three-letter codes) | `{ changed, already }`: the countries the app is sold in, set territory by territory |
| `appstore.listing-save` | `{ bundleId, listings: [{ locale, texts: { name, subtitle, description, keywords, promotionalText, whatsNew }, screenshots?: [https] }] }` | `{ version, locales }`: the editable version's and the app info's localizations; screenshots that changed are replaced |
| `appstore.assets-sync`, `googleplay.assets-sync` | `{ bundleId \| package, repo?, path? (fastlane), ref? (main) }` | the same as a listing save, from fastlane's files in the repository, read with the organization's GitHub connection |
| `appstore.review-submit` | `{ bundleId, version, build, contact? }` | `{ status: submitted \| waiting \| failed, steps: [{ key, status, detail }] }`: version, build (attached once Apple has processed it), contact, submission |
| `googleplay.readiness` (`play_store.rs`) | `{ package }` | `{ store, found, package, defaultLanguage, contactEmail, contactWebsite, listings, images, tracks, live, countries, restOfWorld }` read in an edit that is then dropped |
| `googleplay.listing-save` | `{ package, listings: [{ locale, texts: { title, shortDescription, fullDescription }, screenshots?, icon?, featureGraphic? }] }` | `{ locales }`: one edit, committed once; pictures compared by their SHA-256 |
| `tts.speak` (`media.rs`) | `{ text (at most 4096 characters), voice?, language?, speed?, model? }` | `{ file: { name, mime, size, data (base64) }, ms, voice, model, provider }`: speech as MP3. OpenAI (`gpt-4o-mini-tts` unless the connection or `model` names another, voice `alloy` unless named) ElevenLabs (a voice id, `eleven_multilingual_v2`) or Sarvam (at most 2500 characters in English or ten languages of India, `bulbul:v3`, voice `shubh`; no language named: Hindi for Devanagari, else English) |
| `image.generate` (`media.rs`) | `{ prompt (at most 4000 characters), size?: 1024x1024 \| 1024x1536 \| 1536x1024 \| auto, quality?, model? }` | `{ file, width, height, model, revisedPrompt, provider }`: a picture (OpenAI `gpt-image-1` as JPEG, or a `dall-e` model, its sizes matched to the shape) |
| `analytics.ga-report` (`reads.rs`) | `{ property, from, to, previousFrom, previousTo }` (days YYYY-MM-DD) | `{ totals, previous, days, pages, sources, countries, devices }`: a GA4 property read with the Data API, by the service account of the Google Analytics connection (Viewer of the property) |
| `applestats.reviews`, `playstats.reviews` (`reads.rs`) | `{ appId }`; `{ package }` | `{ reviews: [{ rating, title, text, author, at, version, territory, reply }] }`: the newest 200 App Store reviews; Google Play keeps only the last week's |
| `sonarqube.quality` (`reads.rs`) | `{ project, branch? }` | `{ gate, conditions, measures, issues, analysedAt }`: the quality gate, measures (bugs, vulnerabilities, hotspots, smells, coverage, duplication, debt, lines) and the 100 worst open issues |
| `stt.transcribe` (`media.rs`) | `{ url (https, at most 25 MB), language?, prompt? }` | `{ text, language, seconds, segments: [{ start, end, text, speaker? }] (ms), vtt, provider, model }`: a timed transcript and its WebVTT. OpenAI `whisper-1`, Deepgram (speakers named), ElevenLabs or, when nothing else can, Sarvam `saaras:v4` (at most 30 seconds) |
| `maps.distance` (`maps.rs`) | `{ from: { lat, lng }, to: [{ lat, lng }] (1 to 24) }` | `{ items: [{ meters, seconds } or null where no road leads], provider }` by car without traffic, in the order asked: Google Maps (the server key, Routes API) or Mapbox (Matrix API) |
| `maps.geocode` (`maps.rs`) | `{ address }` (3 to 300 characters) | `{ items: [{ name, lat, lng }] (up to 5, the likeliest first), provider }`: Google Maps (the server key, Geocoding API), Leaflet's address search, Mapbox, MapTiler, HERE or TomTom |

**Said before a recorded call.** `record_notice` on a connection of Twilio, Plivo or Vobiz that records is said to the person who is called when
they pick up, before they are connected (`/api/voice/notice/{connection}/{key}`, signed): Twilio's `<Number url>`, `confirmSound` of the others.
Twilio also says Hindi. Exotel has nothing like it for a plain call: its notice belongs into a flow at Exotel.

**Call recordings** (`recordings.rs`): when a calling connection has "Record calls" on, `calls.costs` also looks for the
recording of each finished call (after 2 and 10 minutes, an hour and a day) at Twilio, Plivo, Vobiz or Exotel, and writes
`recordingUrl` on the delivery. The link is ours (`/api/voice/recording/{delivery}/{key}`, signed for that one call): who has it
hears the sound, fetched from the carrier with the connection's keys each time. Nothing is stored here, and a connection that is
switched off or removed ends its links.

**Who may ask what** (`requests_in::allowed`): AI asks `calendar.*` (the note taker joins the meetings of the connected calendars) and `slack.post` (it posts the notes of a meeting, and no portal keeps the text); Marketing asks `social.pages`, `social.choose-page` and `social.insights`, `tts.speak` and `image.generate` (reel voiceovers and pictures) and `drive.*` (its Google Drive page); Customers `googlebusiness.*` (reviews of its places); Website, Tech, Support and Admin `stt.transcribe` (captions, the transcription studio, calls, recorded team calls); Website `dns.domains`, `dns.records` and `dns.save` (the address of a site); Tech asks `dns.*`, `slack.channels`, `appstore.*` and `googleplay.*` (`requests_in::STORE_WORK`); Communications `slack.channels` and `vobiz.*`; the CRM `maps.distance`, `maps.geocode` and its calling kinds; Finance, Support and Tests `slack.channels`; Tests and Mobile Apps `github.workflow-dispatch` (end to end and stress runs; builds and releases of apps);
Intel `slack.channels`, `gmail.search`, `slack.history`, `github.*` and `mcp.*`; Analytics `analytics.ga-report`, `applestats.reviews`, `playstats.reviews` and `sonarqube.quality`; every portal `storage.upload` and `analytics.track`. Any other request is
answered `failed` ("<portal> may not ask for this kind of work.") and nothing reaches the provider. The connection is looked up in the
organization of the event only. An answer never holds a key: one that contains a secret of its connection is withheld and answered as a failure.

**A call step by step.** A call delivery stays `initiated` until it is over; `phase` says where it is: `agent-ringing`, `customer-ringing`, `talking`. Twilio posts both legs to the connection's address (the customer's names the agent's in `ParentCallSid`); Plivo and Vobiz post the agent's ring, fetch the signed answer link when the agent picks up (`/api/voice/answer`), and post what the dial came to (`?leg=customer`, `?leg=dial`, `ref` is the carrier's id of the call). Steps never go back, and `durationMs` becomes the talk with the customer. Exotel only says how a call ended. Calls from the browser ask `/api/voice/browser/{connection}/{key}` what to do: the address holds a key made for that connection, and only the identity of a member who may call gets through, with the number set for them.

**Calls for the CRM.** The CRM asks `call.connections` and `call.end`, `vobiz.browser-token` and `vobiz.presence` (calling from the browser) and `voice-agent.call`, `voice-agent.result`, `voice-agent.answer` and `voice-agent.answered` (AI calls, out and in) and nothing else. The answer to `call.route` may name a `last` number that rings when nobody of the team picks up, or say that `only` it rings: the AI agent's. The AI voice agent slot (`voice-agent`) holds Vapi: a private API key, the id of the phone number it calls from, the model and an optional voice; the connection test reads that phone number. A call costs at Vapi, and people should be told they talk with an AI.

DNS names are the provider's: Cloudflare writes the whole name (`www.example.com`), the others relative names with `@` for the domain.
Types are A, AAAA, CNAME, MX, TXT and NS; `ttl` 1 is automatic. A `dns.save` or `dns.delete` that is not a dry run is written to the
Deliveries as a "Setup change" (who, what, result). A record that is already gone is an error, never a silent success.

**App stores.** `appstore.*` uses the App Store Connect connection (issuer id, key id, private key: a JWT of 20 minutes signed with ES256),
`googleplay.*` the Google Play one (a service account; its token is kept in the connection's secrets until it ends). Pictures are fetched
over https only, PNG or JPEG, at most 8 MB each and 10 per language; at most 12 languages. Every change is written to the Deliveries as a
"Setup change". Google Play lets no tool set the countries, so there is no `googleplay.availability-set`.

**Posting to Slack** needs no new kind: a portal saves a record of its module `slack-messages` with `status: "queued"`,
`channel` (an id from `slack.channels`), `text`, and optionally `title` and `link` (Communications and Tech may). It is sent through the
Slack connection with retries, and a delivery row (`channel: slack`) says what came of it.

**Status cards.** `integrations.slots.created` and `.updated` (all again on `platform.snapshot.requested`) carry one kind of connection each:
`{ slot, name, state: working | attention | off | none, message, provider, connection, connections }`. Members can read the same with
`GET /api/o/{org}/slots` and the MCP tool `get_connection_status`. Communications asks for its five kinds as `connections.status` and shows them on its
dashboard.

## Events for other portals

| Event | When | Values |
| --- | --- | --- |
| `integrations.templates.created`, `.updated`, `.deleted` | The provider's WhatsApp templates changed; all again (as `.updated`) on `platform.snapshot.requested` from communications, marketing, workflows, agents, ai or crm | `name`, `templateId`, `language`, `category` (marketing, utility, authentication, other), `status` (approved, pending, rejected, paused, disabled, other), `reason`, `header` (none, text, image, video, document, location), `headerText`, `body`, `footer`, `buttons`, `variables` (how many), `variableNames`, `provider`, `connection`, `connectionName` |
| `integrations.numbers.created`, `.updated`, `.deleted` | The organization's WhatsApp, SMS and calling numbers; all again (as `.updated`) on `platform.snapshot.requested` from agents or ai | `channel`, `number`, `label`, `connection`, `provider`, `active` |
| `integrations.inbound-calls.created` | A call rings on the organization's number: Twilio, Plivo and Exotel post it to the connection's address ("Receive messages and reports"); the same carrier id is told once. Communications writes the call and routes it | `from` (the caller), `to` (the number called), `reference` (the carrier's call id), `provider`, `connection`, `contact` (the caller's name when the carrier knows it), `at` |
| `integrations.inbound-calls.updated` | An incoming call that rang people ended (Twilio, Plivo, Vobiz with **Incoming calls ring people** on): the phones the CRM named with `call.route` ring one after the other, 20 seconds each, then the connection's shared phone, and then the caller hears its message (`pickup.rs`). `created` says so with `ringsPeople` | `from`, `to`, `reference`, `provider`, `connection`, `status` (`answered` or `missed`), `phone` (who took it), `seconds` |
| `integrations.alerts.created` (the module `alerts`, kept as a list) | A working connection stopped working or works again, its sign-in ends within days, or its credit is low | `kind`, `title`, `message`, `connection`, `connectionName`, `provider`, `slot`, `isDefault`, `link` |
| `integrations.ai-models.created`, `.updated`, `.deleted` | The models the AI connections can use; all again for the AI portal on `platform.snapshot.requested` | The fields of the module `ai-models` |
| `integrations.message-rates.*` | The organization's message prices; all again (as `.updated`) for marketing on `platform.snapshot.requested` | `name`, `category`, `countryCode`, `price` |
| `integrations.inbound-emails.created`, `integrations.shipping-answers.created`, `integrations.shipments.*`, `integrations.post-removal-answers.created` | See above | See above |
| `integrations.payments.updated`, `.checkouts.updated`, `.refunds.updated`, `.payouts.updated`, `.account-checks.updated`, `.settlements.created`, `.payment-answers.created` | See Payments | See Payments |
| `integrations.push-tokens.expired` | A push service no longer knows a device | `device`, `reason`; `source` is `marketing.push-devices:<id>` |

Templates are read every 6 hours, when Meta says one changed, and on **Read templates now**. Communications can send a new one for
approval or delete one (`template_new.rs`) at Meta, WAPI, Gupshup and AiSensy; at Meta the token needs `whatsapp_business_management`. A message naming a template
that is refused, paused, still in review, missing its file or given too few values fails with that reason before WhatsApp is
asked; a template not in the list is sent as it is.

Push devices come from `marketing.push-devices.*`; their tokens are kept sealed here. A browser gets a push without
content, and the site's service worker then fetches the newest notification.

## Is every connection well

Working connections are tested once a day (not those whose test costs something). `GET /attention` lists what needs a
person, worst first. `GET /connections/{id}/diagnostics` checks everything about one connection without calling its
provider. The credit limit for the low-credit alert is a field of the connection; the courier's wallet counts as credit too.

## What an account has

- **Slack**: what the bot may do and what it lacks, the channels it sees, adding it to a public one, the default channel.
- **WhatsApp number** (Meta, WAPI, Gupshup, AiSensy): name review, quality, and how many new people it may write to a day.
- **Check first**: would this WhatsApp message be taken, and what does it cost? The number, the template with its values and
  the file are looked at; nothing is sent.
- **Message prices** (module `message-rates`): the organization's own price per kind and calling code, in its currency. The
  price with the longest fitting code counts; providers do not tell theirs.
- **AI models**: the key's models read from the provider, with price and end date where it tells them, and the one in use.
- **By portal**: what each portal sends through in each slot, and another connection for it.

## API (`/api/o/{org}`)

Reading connections and `attention` is open to members; everything else asks for an owner or admin.

| Route | What it does |
| --- | --- |
| `GET, POST /connections`, `PUT, DELETE /connections/{id}` | The connections; secrets are never in an answer. `notes` and `portals` (kept for these portals alone) are part of the body |
| `PUT /connections/{id}/default`, `/active` | Default of its slot; on or off |
| `POST /connections/{id}/test`, `/send`, `/upload`, `/authorize` | Test, one real send, one upload, sign-in. 30 tests and 10 sends per person and minute |
| `POST /connections/{id}/inbound` | The address for reports and messages; `{"renew": true}` makes a new one |
| `GET /connections/{id}/diagnostics`, `GET /attention` | What is wrong, and where |
| `GET /webhooks?connection=&result=&limit=`, `POST /webhooks/{id}/replay` | What providers posted |
| `GET /calls?connection=&failed=&limit=` | Requests to providers |
| `POST /connections/{id}/templates/sync` | Read the WhatsApp templates now |
| `GET /connections/{id}/balance`, `/call-records?page=&number=&from=`, `/call-records/{call}` | The carrier's credit and calls; everything it keeps about one |
| `POST /connections/{id}/reconcile` | Ask what became of messages without news; `{asked, news}` |
| `GET /connections/{id}/slack`, `POST …/slack/join`, `PUT …/slack/channel` | Permissions and channels; `{"channel"}` to join or to use by default |
| `GET /connections/{id}/models`, `PUT /connections/{id}/model` | The models of an AI key; `{"model"}` chooses one |
| `GET /ai-models`, `POST /ai-models/sync` | The catalogue with the defaults and limits (members may read); read it from the providers now |
| `PUT /ai-models/{id}/price`, `PUT /ai-model-limits`, `PUT /ai-defaults` | An own price or end date; when a model counts as dear and how early its end is told; the model per kind of question, and for pictures, speech and transcripts |
| `POST /connections/{id}/rates`, `POST /shipments/{id}/{track,label,cancel,retry,return}` | What a courier asks; where a parcel is, its label, calling it back, another try or the way back after a failed delivery |
| `POST /connections/{id}/mail` | Read the inbox now; `{told, busy, started}` |
| `POST /connections/{id}/warmup/revoke` | Take Google's access back (Gmail, managers); `{removed, note}` |
| `POST /connections/{id}/social`, `…/social/subscribe` | Read a social account now, `{told, busy}`; ask Meta to post its news to the address, `{fields}` |
| `GET /connections/{id}/number`, `POST /connections/{id}/preflight` | How a WhatsApp number stands; check a message (the body of `/send`) |
| `GET /whatsapp-cost?category=&to=&count=` | What messages cost by the price list (members) |
| `GET, PUT /portals` | Which connection each portal uses (members may read); `{"portal", "slot", "connection"}`, empty for the default |
| `POST /connections/export`, `/import` | The connections as a file, and back; `{"preview": true}` says what an import would do |
| `POST /connections/{id}/code` | `resend` or `check` a sign-in code (MSG91 OTP) |
| `POST /connections/{id}/run` | `{kind, args}`: the work of the table above, done now (owners, admins and the members named for the group); `{ok, data}` |
| `GET /slots` | The status of each kind of connection (members) |
| `GET /managers` | Who manages which group of connections, the members, and whether keys ask for a code |
| `PUT /managers/delegates/{group}` | `{emails}`: the members who may manage that group (an empty list: owners and admins only) |
| `PUT /managers/step-up`, `POST /managers/code` | `{on, code}` turns on or off the rule that a key change needs a code from the owner's email; the second sends that code. Export, import and every key change then take `code` |
| `GET /calling/agents`, `PUT /calling/agents/{email}`, `POST /calling/presence`, `GET /calling/me` | Who may make and take calls, from which number, and how their apps stand; a member's own app reports itself |

## MCP tools

`list_providers`, `list_connections`, `list_connections_needing_attention`, `diagnose_connection`, `test_connection`,
`set_default_connection`, `switch_connection`, `list_webhook_posts`, `replay_webhook_post`, `list_provider_calls`,
`sync_whatsapp_templates`, `get_carrier_balance`, `list_carrier_calls`, `get_carrier_call`, `list_portal_connections`,
`assign_portal_connection`, `get_slack_workspace`, `join_slack_channel`, `set_slack_default_channel`, `check_whatsapp_number`,
`check_whatsapp_message`, `estimate_whatsapp_cost`, `list_ai_models`, `set_ai_model`, `list_ai_catalogue`, `sync_ai_models`,
`set_ai_model_price`, `set_ai_default`, `set_ai_cost_limits`, `get_shipping_rates`, `track_shipment`, `get_shipping_label`,
`cancel_shipment`, `read_mailbox`, `revoke_warmup_access`, `read_social_account`, `subscribe_social_webhooks`, `remove_published_post`, `search_stock_media`, `transcribe_recording`, `speak_text`, `generate_image`,
`transcribe_recording_timed` (the file made is kept in the organization's files and linked), `check_tax_number`,
`upload_file_to_storage`, `get_connection_status`, `list_connection_managers`, `set_connection_managers`, `list_dns_domains`, `list_dns_records`,
`save_dns_record` (`dry_run`), `delete_dns_record`, `list_slack_channels`, `list_mcp_server_tools`, `call_mcp_server_tool`, `list_database_collections`,
`find_database_documents`, `track_analytics_event`, `list_vobiz_applications`, `list_vobiz_numbers`, `save_vobiz_application`, `attach_vobiz_number`,
`detach_vobiz_number`, `search_gmail`, `get_gateway_payment` (what a gateway says of one payment now), `read_gateway_settlements` and
`refresh_delivery_status`, for owners and admins. No tool takes or shows a key. Making another connection the default, switching one on or off, giving a portal another
one, joining a channel, choosing a default channel or a model, cancelling a parcel, deleting a post and checking a tax number ask
for a confirmation. Money moves only from Finance: its tools `send_to_gateway` and `refund_payment` do that.

## Providers added for Communications

| Provider | Category | Test | Send |
| --- | --- | --- | --- |
| Slack (`slack`) | chat | `auth.test` with the bot token | `chat.postMessage`, then `chat.getPermalink` for the link |
| MSG91 OTP (`msg91-otp`) | sms | Today's widget analytics report | Widget `sendOtp` (MSG91 makes and checks the code; the request id is the reference) |

The two answer refusals with HTTP 200 (`ok: false`, `type: "error"`, `status: "fail"`); those are failures with the
provider's reason. Adapters run against a local mock in `mock_tests.rs`.

## Files

Storage connections take uploads: **Upload** on the connection, or `upload_file_to_storage`. Google Drive is one too, in its own slot: files go
into the connection's folder, stay private, and the link is their page in the Drive. Its permission (`drive.file`) covers only
what was made through the connection, unless its **access** is `read` (`drive.readonly`, the whole Drive) or `manage` (`drive`,
sharing too); both are restricted scopes Google has to verify, and the connection is authorized again after the change.

## Web (`web/src`)

`/s/<token>` is the public page for a one-time code (`PublicCode.tsx`); everything else is the portal.

Connections with what needs attention, the connect form, Send a test (`SendTestDialog.tsx`: a channel for Slack, a phone
and then the code for an OTP widget, a token for push), where to enter the address for reports (`ReceiveDialog.tsx`) and the
logs of one connection (`LogDialogs.tsx`: diagnostics, webhook log, provider calls, call records), what its account has
(`AccountDialogs.tsx`), what each portal uses (`PortalsPage.tsx`), the AI models with their prices and defaults (`ModelsPage.tsx`) and
the parcels (`ShipmentsPage.tsx`; `RatesDialog.tsx` asks a courier for its prices). Forms use React Hook Form with
Yup schemas (`schemas.ts`; the fields of a connection come from `providers.json`, and so do their checks): what is wrong shows under its
field. A dialog that stays open after it did its work is a `StayDialog.tsx`. Run the tests with `npx vitest run --root portals/integrations/web` from `core/platform`.

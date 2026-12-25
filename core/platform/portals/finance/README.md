# Finance portal

`finance.dashapp.cloud`. Money in, money out and the numbers on top of it. The records are defined in
`portal.json`. A Rust extension (`server/src/`) does the money work on those records, and custom pages
(`web/src/`) show it.

## Sections

| Section | What it does | Where |
| --- | --- | --- |
| Overview | KPIs and charts from `portal.json` | engine |
| This month | What came in, went back and went out from the 1st to today, next to the same days of the month before | `ThisMonth.tsx`, `GET /finance/month?today=`, `month.rs` |
| Company money | Billed, received, spent and left for the days chosen, by month and by cost (ledger, claims, payroll), with what customers owe and what is owed to suppliers now | `Company.tsx`, `GET /finance/company?from=&to=`, `books.rs` |
| Startup dashboard | Revenue, MRR/ARR, growth, gross and net profit, burn, runway, customers and payment health for a period, each compared with the period before. Cash in the bank, fixed costs and ad spend are entered by hand. A drawer says what each figure means and how it is worked out, and holds the organization's own figures (name, unit, group, one value a month). New leads, leads won, new sign-ups and orders are counted from what other portals tell; a value entered by hand for the period wins. | `Startup.tsx`, `Metrics.tsx`, `GET /finance/startup`, `GET\|PUT /finance/metrics`, `DELETE /finance/metrics/{key}`, `startup.rs`, `metrics.rs` |
| Expense dashboard | Ledger totals by repayment status, what is still owed to the people who paid, this month against last, and breakdowns by category, related type, project or client, who paid and repayment method, for what the ledger's filters choose | `ExpenseDashboard.tsx`, `LedgerFilters.tsx`, `GET /finance/ledger/dashboard`, `dashboard.rs` |
| Payment logs | Totals for a period (received, refunded, kept, pending, failed) that follow the search and filters, the list as a PDF, and every payment with its ids, the invoices it pays, its refunds and all that happened to it. Each payment shows its steps (asked for, received, failed, refunded, matched, receipt) and whether it is stuck; a pending one is settled by what the bank says, and one from the gateway can be asked about there. A step that failed (the receipt, a refund, an answer that never came) is tried again alone or all together. Receipt as a PDF or by email; refund in full or in part, and for a cancellation the organization's rule says what is kept. The list follows new payments each minute. | `Payments.tsx`, `PaymentDetail.tsx`, `RefundDialog.tsx`, `GET /finance/payments/{summary,pdf,:id}`, `GET /finance/payments/{id}/cancellation-plan`, `POST /finance/payments/{id}/{settle,retry}`, `payments.rs`, `steps.rs` |
| Reconcile | What the shop, the Client portal and the payment gateway reported in a period (12 months unless chosen) against what is recorded here: missing payments and refunds, payments without an answer, money that looks entered twice, payments in another currency or never paid out, settlements that do not add up. A person settles each one or writes down why it is right. | `Reconcile.tsx`, `GET /finance/reconcile?from=&to=`, `POST /finance/reconcile/explain`, `reconcile.rs` |
| Failed payments | A case opens with the customer, the payment, the customer's proof and what happened. Review (approve or reject, with a note the customer reads and is emailed), then refund. An approval asks for the refund, so it also stands on the Refunds page; finishing either finishes both. An open case is compared with the books (its own payment, and others of the same customer and amount), and a person records what the bank says. AI can read the proof and lay it beside the case: advice only, it writes nothing and moves no money. | `FailedPayments.tsx`, `ProofReader.tsx`, `proof.rs`, `POST /finance/failed-payments/{id}/{review,refund,verify,proof}`, `GET /finance/failed-payments/{id}/evidence` |
| Refunds | Full or partial, every step with who and when. A refund is marked sent, paid back or failed, sent again, or dropped (its amount goes back to the payment). A paid-back refund tells the customer. An open refund shows how it is made up, its order, the other refunds of the payment and whether it is stuck. | `Refunds.tsx`, `RefundParts.tsx`, `GET /finance/refunds/{id}`, `POST /finance/refunds/{id}/step` |
| Order refunds | Cancelled orders and returned goods whose money is not all back yet, with the stuck ones (3 days) marked; ask for the refund from here | `OrderRefunds.tsx`, `GET /finance/order-refunds?today=`, `POST /finance/order-refunds/{key}/refund`, `orders.rs` |
| Cancellations | What was cancelled in a period: paid, given back, kept and still waiting, by month and by reason | `Cancellations.tsx`, `GET /finance/cancellations?from=&to=`, `orders.rs` |
| Round-offs | What rounding bills up to a whole amount added, per payment and in total, by words, status and method. Each opens its payment. | `RoundOffs.tsx`, `GET /finance/round-offs` |
| Invoices | Lines with quantity, price, discount and tax; draft, issue, send, remind, cancel, copy; payments recorded or matched; PDF and a link without sign-in. A won CRM deal makes a draft. `?invoice=<id>` in the address opens one: the Tracker links to its drafts this way. | `Invoices.tsx`, `InvoiceEditor.tsx`, `/finance/invoices...`, `invoices.rs`, `billing.rs` |
| Recurring invoices | An invoice made again every week, month, quarter or year. Each day leaves a draft; a person issues it. Pause, go on, end, or make the next one now. | `Recurring.tsx`, `GET\|POST /finance/recurring`, `POST /finance/recurring/{id}`, `POST /finance/recurring/{id}/{state,run}`, `recurring.rs` |
| Money owed to you | Issued invoices not fully paid, by how late they are (not due, to 30, to 60, over 60 days), by customer and one by one | `Receivables.tsx`, `GET /finance/receivables?today=`, `books.rs` |
| Find a payment | Any id, reference, email or bank number across payments, invoices, refunds and money paid out | `Trace.tsx`, `GET /finance/trace` |
| Payouts | Payment-release requests: approve in full or in part, or reject. A shortfall over what was collected needs a funding note. Approved releases get the day the payout schedule gives them (`dueOn`), and are then marked paid, or kept in the payee's wallet (`outcome: "wallet"`, see Wallets); a failed one can be paid again (`outcome: "retry"`). What is due today, late and later stands on top. The payout schedule is set here too. Several payees can be asked for in one request with a title, terms, a period, the parts of each amount and what was earned before commission and tax; all of it is approved at once (one that may not be approved stays and says why), and each payee keeps their bills. | `Payouts.tsx`, `ReleaseRequest.tsx`, `DueCard.tsx`, `FailedList.tsx`, `GET /finance/due`, `POST /finance/releases`, `GET /finance/releases/{id}`, `POST /finance/releases/{id}/approve`, `POST /finance/payouts/{id}/evidence`, `releases.rs` |
| Payees and cycles | Everyone money goes out to: what they asked for, what is to be paid, what they got, what stands in their wallet and the balance, all their requests, and a payout cycle of their own (at once, weekly on a day, at month end) | `Payees.tsx`, `GET /finance/payees?today=`, `PUT /finance/payees/cycle`, `payees.rs` |
| Bank account checks | A person looks an account up at the bank and records the registered name; the match with the typed name is worked out. A record of a check holds the last four characters only. Where payouts go through the gateway, the bank can be asked there. | `BankChecks.tsx`, `GET /finance/bank-checks`, `POST /finance/withdrawals/{id}/{check,check-with-bank}`, `payees.rs` |
| Accounts from payees | Accounts payees sent from the Client portal. An owner or admin checks each at the bank first; only a verified one can be chosen for a withdrawal | `PayeeAccounts.tsx`, `GET /finance/payee-accounts`, `POST /finance/payee-accounts/{id}/{check,number}`, `payee_accounts.rs` |
| Withdrawals | Decide (approve, approve part, reject, with an acknowledgement for unverified accounts and the minimum per payee type), then settle. A failed one can be sent again (`processing`) or rejected, and the number of tries is kept. Every step is logged. | `Withdrawals.tsx`, `DueCard.tsx`, `FailedList.tsx` |
| Send money | Pay a verified account, or one typed in twice and acknowledged. A form sent twice makes one transfer (`requestId`). A failed one can be sent again. | `SendMoney.tsx`, `FailedList.tsx` |
| Payroll | Runs HR approved: release them for a date (today to 60 days ahead), or send them back with a note. A run opens with every salary: mark many at once as sent, paid, failed or held, or pay a held one. The run is paid (`completed`) when only held ones are left. | `Payroll.tsx`, `PayrollRun.tsx`, `GET /finance/payroll/{id}`, `POST /finance/payroll/{id}/{release,return,salaries,paid}`, `salaries.rs` |
| Salary payments | Every salary of every run: who was paid, who waits, whose payment failed and why | `Salaries.tsx`, `SalaryDrawer.tsx` |
| Rental desk | The things for rent with how many there are, are out, are booked ahead and are free; what is out today, what is late, and marking it back. Renting a thing out fills in its name, owner, rent and deposit, and is refused when not enough pieces are free. | `RentalDesk.tsx`, `GET /finance/rental-desk`, `PUT /finance/rental-items`, `rental_desk.rs` |
| Rented items | Book an item within the rules (rentals on or off, how long before the start booking closes), then close it: returned, damaged or released. The deposit, the owner's share and the commission are worked out, and what goes back becomes one refund that moves with its steps, through the gateway when the payment is known. Each rental opens with its money, photos, terms, refund and history. A rental nobody closed is released by itself some days after its last day. | `Rentals.tsx`, `RentalDrawer.tsx`, `GET /finance/rentals/{id}`, `POST /finance/rentals/{id}/{close,refund,payment,photos,terms}`, `rentals.rs` |
| Ledger | Company spend with its bill, who paid it, repayment (the status is worked out from the amounts) and refunds received. Search, filters (also "only without a bill"), paging and totals of what is chosen are on the server. The form offers the project, vendor and people names already used, and links an expense to a CRM customer, a CRM deal or a client project. | `Ledger.tsx`, `Related.tsx`, `LedgerDialogs.tsx`, `LedgerFilters.tsx`, `GET /finance/ledger`, `GET /finance/ledger/names`, `GET /finance/ledger/records`, `DELETE /finance/ledger/{id}?version=`, `ledger.rs` |
| Bills to pay | Ledger expenses with a day to pay the supplier by: open, late, due in 7 days, and paid. An owner or admin marks one paid after paying it at the bank, or takes that back. Nothing is paid from here. | `Bills.tsx`, `GET /finance/bills?today=`, `POST /finance/bills/{id}/paid`, `bills.rs` |
| Employee expenses | Claims from the Employee portal: what waits, what is to pay and what was paid this month; each opens in full, with what the manager answered in the Employee portal; review, also for less than was claimed (with a note), then mark paid | `Expenses.tsx`, `GET /finance/expenses/summary` |
| Budgets | Budgets, and what each cost centre spent of its budget in a month. A budget for a longer period counts in equal parts. People who may only read get the list without its buttons | `Budgets.tsx`, `GET /finance/budget-report?month=`, `books.rs` |
| Expense settings | Ledger option lists (categories, payment methods, repayment methods, related types, cost centres): built-in defaults with the organization's own on top, and how many expenses use each. An added option in use is switched off, not deleted. | `ExpenseSettings.tsx`, `GET /finance/expense-options` |
| Profit calculator | For one or more offerings: what customers pay, the tax inside it, the business fee, the channel's cut, the supplier's and the partner's shares, and expenses by who bears them, per batch and over all batches. The price can include the tax and the business fee, only one of them, or neither. Charts show where the money goes; the report is a PDF, and a saved scenario can be emailed to a colleague. Scenarios can be saved, opened again and changed. | `ProfitCalculator.tsx`, `ProfitReport.tsx`, `PUT /finance/profit-scenarios/{id}`, `POST /finance/profit/pdf`, `POST /finance/profit-scenarios/{id}/email`, `money::calculate_profit`, `report.rs` |
| Invoice settings | Business details, numbering, tax rates with parts, terms, rounding, reminders, and the heading, terms, footer and email text of each document, with a live sample | `DocSettings.tsx`, `/finance/doc-settings`, `documents.rs` |
| Exchange rates | What one unit of another currency is worth in the organization's own, from a day until the next rate. Typed in by an owner or admin, kept in whole millionths in `_fx_rates`, each change in the history. | `Rates.tsx`, `GET\|PUT /finance/rates`, `fx.rs` |
| Payment gateway | What goes through the connected gateway (off at first), the limits, what is ready to send, what was sent and where it stands, and what the gateway paid into the bank | `Gateway.tsx`, `GET\|PUT /finance/gateway`, `GET /finance/gateway/ready`, `POST /finance/gateway/{send,ask}`, `GET /finance/settlements`, `gateway.rs`, `gateway_news.rs` |
| Default deductions | Tax registration (the kind of number, its name, the number and the rate), the platform fee, commissions and what the price includes. Changing a registration asks first. | `Deductions.tsx`, `tax.rs` |
| Alert settings | Which finance events alert whom, on which channel, with a test of each rule (once a minute) | `Alerts.tsx`, `POST /finance/alert-rules/{id}/test` |
| Read-only people | Members who may read all of Finance and change nothing, in pages, routes and MCP tools alike: the pages hide what they may not do and say why. Owners and admins always keep their rights. | `Access.tsx`, `GET\|PUT /finance/access`, `GET /finance/access/me`, `access.rs` |
| Messages sent | Every alert and every email to a customer or payee, and whether it was sent | engine module page |
| Change history | Who changed which money record or setting, when, and the old and new values | `History.tsx`, `GET /finance/history`, `history.rs` |

**Who writes what.** Expenses, ledger, refunds, failed payments, payment releases (payouts), withdrawals, transfers, payroll,
salaries, rentals, things for rent, settings, profit scenarios and alert messages are `"writes": "extension"`: the generic records API and MCP
refuse to create, change, delete or restore them (403), so a status, an amount approved or a bank reference can only
come from the routes above. New failed payments, payment releases, withdrawals and rentals go through
`POST /api/o/:org/finance/new/:module` (`{ values }`, any member): the record starts undecided (`open`, `pending`,
`booked`) whatever status or decision fields it carries, and only an owner or admin may mark a withdrawal's account
as verified. The "All …" logs on those pages use this route for "New". Budgets, expense options and
alert rules stay plain records. Invoices and payments do too, with a check before each write: the generic form can only
make or change a draft invoice, and cannot change the money of a payment that has refunds or matches.

Reading is open to every member of the portal. Decisions that move money and every setting need an owner or admin of
the organization, or a platform admin. Adding a ledger expense and saving a profit scenario are open to all
members.

Nobody decides their own money: an expense claim they submitted, or a payment release or withdrawal paid to their own
email, needs another owner or admin (403). When the organization has no other owner or admin, they may.

**Tax numbers and bank accounts.** A tax number is checked by its kind (`tax.rs`; `other` takes any number), a bank account by
its method (`accounts.rs`: IBAN with its checksum, SWIFT/BIC, IFSC, sort code, routing number, UPI). Amounts and labels use the
organization's currency.

**Account numbers.** Withdrawals and transfers keep only the last four digits (`•••• 9012`). The full number is sealed
with `FINANCE_SEAL_KEY` (32 random bytes, base64; `deploy.sh` creates it, the portal does not start without it, and
losing it loses the stored numbers) in `_bank_vault`. Owners and admins open one with
`POST finance/{withdrawals,transfers}/{id}/account`, the Reveal button in the payout dialogs; every look is written to
`_bank_reveals`. Numbers kept in full by earlier versions are sealed at start.

## Calculations

- **Round-off:** a bill is rounded up to the next whole unit, worked out in minor units. `118.00000000000001` stays 118.
- **Ledger repayment status:** rejected stays rejected. Otherwise nothing paid back is pending, the full amount is full,
  and anything in between is partial. Refunds received never exceed what is left of the expense, and the amount can
  never drop below the refunds already recorded.
- **Expense dashboard:** "still owed back" is the pending and partial totals minus what has already been paid back on
  them. This month and last month ignore the date filter.
- **Rentals:** commission is charged on rent only. A damage claim comes out of the deposit and never exceeds it. When
  deposits are non-refundable, the deposit goes to the owner. An item that never went out gets its deposit back, plus
  the rent when the settings say so.
- **Profit calculator:** the settings say what the price includes (`priceIncludes`); by default tax is inside it. The business fee, channel cut and commissions are taken in that
  order. Results are reconciled in minor units.
- **Startup dashboard:** gross profit is the platform fee kept on each payment (`payments.fee`). Spend is the ledger
  net of refunds, plus approved and paid claims, plus released payroll (gross plus employer cost). Burn is spend per
  month in the period. Runway is cash in the bank divided by burn.

- **Invoices:** every amount is worked out on the server in whole minor units (half up): line, discount, tax per rate (and
  its parts), then the round-off when totals are rounded. The browser only shows the answer of `invoices/preview`.

## Invoices

- A draft has no number. Issuing takes the next number of its series under a lock (`_doc_series`), so numbers have no gaps
  and no duplicates, also when two people issue at once. An issued invoice is never edited: cancel it and copy it.
- `sent`, `partially-paid`, `paid` and `overdue` follow from the matched money and the due date. Money is matched in
  `_invoice_payments`; one payment can pay several invoices, and never more than it has or they need. Recording a payment or
  a refund carries a `requestId`: sent twice, it is saved once.
- The hourly job `finance.invoices` marks late invoices and sends the reminders that are due, each once.
- `/s/<token>` shows an invoice, receipt or payment statement without sign-in, until the link is closed or expires.
- The PDF writes Western letters only. A document with others is refused with a message; its link page prints it.

### Recurring invoices

A plan is kept in `_recurring_invoices`. The hourly job makes the drafts that are due, each day of a plan once, also when two
rounds run at the same moment. After a pause of the server it makes up for at most 12 missed runs of a plan. `{month}` and `{date}` in a line or
a note become those of the invoice. A draft that cannot be made (a tax rate that is gone) leaves its reason on the plan.

### GST

With a GST number in Default deductions an invoice has a place of supply (the customer's own state when left empty) and each
line can carry an HSN or SAC code (`gst.rs`). In the business's own state a rate is split into CGST and SGST, in another one
it is IGST. The total is the same. The paper, the link page and the PDF show both. Without a GST number nothing changes.

### A page to pay on

`payOnline` in the invoice settings (off at first) asks the connected gateway for a page for each issued invoice
(`pay_pages.rs`, kept in `_invoice_pages`). Its address becomes the invoice's payment link, unless a person wrote one. What is
paid there comes back as a payment of the gateway and is matched to the invoice once.

## Wallets

`server/src/wallets.rs`. Some organizations pay every approved release to the bank; others let payees ask for their money when they
want it. The setting `payoutsTo` (`bank`, the start, or `wallet`) says where approved releases go; an owner or admin can also put
one approved or failed release into the wallet. Only payees with an email address have one: the address is who they are.

- **Available** is the approved amounts of the releases that are `in-wallet`, less every withdrawal asked for from the wallet that was
  not rejected: what was asked while it waits, what was approved after that. A partly approved request gives the rest back. One that
  failed at the bank keeps its money back until it is sent again or rejected.
- Releases paid to the bank, and withdrawals Finance entered itself, are not part of it. A release in the wallet is never paid out directly.
- The **accounts** a payee can choose are those they sent themselves and Finance verified, and those their withdrawals named before; one whose last check failed is not offered. A new
  account is entered by Finance first (`POST /finance/new/withdrawals`). A request takes the account as it was checked.

| Event | Data |
| --- | --- |
| out: `finance.payee-wallets.snapshot` | `org`, `values`: `email` (small letters), `available`, `currency`, `minimum` (the smallest withdrawal), `accounts`: a list of `id`, `label`, `last4`, `verified`; `cycle`, `day` and `nextPayout` (when releases are paid out). One per payee, after each change of their releases and withdrawals or of the minimums, and for everyone when the Client portal starts (`platform.snapshot.requested`). Never a whole account number. The latest `occurredAt` counts. |
| in: `client.withdrawal-requests.created` | `id`: the request; `values`: `email`, `amount`, `accountId` (an `id` of `accounts`), `note`. Only from `client`; the same event from any other portal is dropped. |
| out: `finance.withdrawal-requests.updated` | `id`: the request; `values`: `requestId`, `email`, `status`, `reason`, `amount`, `withdrawal`. At once (`pending`, or `rejected` with the reason), and at every later step of the withdrawal (`approved`, `partially-approved`, `processing`, `paid`, `failed`, `rejected`). |

A request is checked for the amount (two decimals at most, not more than is available, not under the minimum of the payee's kind), the
account (it belongs to that address in the same organization) and at most 10 requests that wait. Requests of one payee are taken one
after the other under a lock, so two at once never take more than there is. An event makes one withdrawal however often it arrives; a
refusal stands too (`_wallet_requests`), so the same event makes nothing later when there is more money: ask again with a new one.
Finance trusts the Client portal that the person signed in with that address.

## From payees and payers

Finance is ready for three events of the Client portal. **They are not in `bindings` yet**, because a portal may only listen to
what somebody sends. When the Client portal sends them, add `payee_accounts::ADDED`, `payee_accounts::CYCLE` and
`claims::EVENT` to `Finance::bindings` in `main.rs`.

| Event | Data |
| --- | --- |
| in: `client.payout-accounts.created` | `id`: the request; `values`: `email`, `holder`, `method` (`upi`, `imps`, `neft`, `iban`, `uk-bank`, `us-bank`, `swift`), `code` (IFSC, sort code, routing number or BIC), `upi`, `accountSealed`: the number sealed with `PAYEE_TRANSIT_KEY` (32 random bytes, base64, the same in Client and Finance) for the words `<org>\|payee-account\|<id>`. Never the number itself. |
| in: `client.payout-cycles.created` | `values`: `email`, `cycle` (`immediate`, `weekly`, `month-end`, `default`), `day` |
| in: `client.payment-claims.created` | `id`: the claim; `values`: `email`, `name`, `reference`, `amount`, `message`, `ticket` |
| out: `finance.payout-accounts.updated` | `values`: `requestId`, `email`, `status` (`waiting`, `verified`, `failed`, `refused`), `reason`, `accountId`, `account` (masked) |

An account waits until an owner or admin has checked it at the bank; before that nothing can be paid to it. A payee has at most 3
that wait. The number is opened once, sealed again with Finance's own key, and shown only on a click that is written down. Without
`PAYEE_TRANSIT_KEY` a bank account is refused; UPI works. The payee is told by email when an account is added, and when a
withdrawal goes to an account it never went to before. A claim opens one failed-payment case; a second claim on the same payment goes on
its log. The picture of a payer stays with their support ticket: files do not cross portals.

## Payees

With "Tell payees" on, a payee with an email address is told when a payment release, withdrawal or transfer is approved,
refused, paid (with a link to the statement) or failed. A failure does not show the internal reason.

## AI assistants

Owners and admins (and people given access) have tools for what the pages do: read an invoice, payment, totals, history
or the invoice settings, find a payment, draft, edit, copy, issue, send, remind and cancel invoices, record, match and
refund payments, move refunds, send receipts, and review, pay and settle claims, payouts, withdrawals, transfers, payroll
and rentals (`tools.rs`). For payroll and spend there are also `payroll_run_detail`, `update_salaries`, `mark_payroll_paid`,
`payments_due`, `expense_claim_totals`, `ledger_expenses`, `expense_dashboard`, `add_expense`, `delete_expense` and
`save_profit_scenario`. `ledger_records` lists the records an expense can be linked to, and `read_payment_proof` has AI read a customer's proof. The money desk adds, to read: `order_refunds`,
`cancellations`, `cancellation_plan`, `refund_detail`, `reconcile_payments`, `failed_payment_evidence`, `release_request`, `payees`,
`bank_account_checks`, `rental_desk`, `rental_detail`, `gateway_settings`, `ready_for_gateway`, `settlements`, `month_comparison`, `finance_metrics` and `finance_access`; and to change: `refund_order`, `settle_payment`,
`verify_failed_payment`, `explain_difference`, `request_releases`, `approve_releases`, `set_payout_cycle`, `check_bank_account`, `set_gateway_settings`, `send_to_gateway`, `check_account_with_bank`, `ask_gateway`,
`save_finance_metric`, `email_profit_report`, `test_alert`, `retry_payment_steps`, `book_rental`, `save_rental_item`, `close_rental`, `refund_rental_again`, `set_rental_payment` and `set_finance_access`. The books add `receivables`, `company_money`, `budget_report`, `bills_to_pay`, `mark_bill_paid`, `recurring_invoices`, `create_recurring_invoice`, `change_recurring_invoice`,
`set_recurring_invoice`, `run_recurring_invoice`, `payee_accounts`, `check_payee_account`, `exchange_rates` and `save_exchange_rate`. They run the same code as the routes; those that move or end money ask for a confirmation.

## Payment gateway

The gateway is connected in Integrations, which keeps its keys. Finance decides what moves and only exchanges events with it.

**Coming in.** `integrations.payments.updated` writes or moves on a payment, found by the gateway's payment id, its order id with the
same amount, or the reference. It goes forward only: authorised, then captured; an older event never takes it back. A payment another
portal tells of as well stays one payment. A refund made on the gateway's own page becomes a refund here. A payment in another currency
than the organization's is not added up; it shows in Reconcile. `integrations.settlements.created` writes what the gateway kept on each
payment (`gatewayFee`, `gatewayTax`, `settlementId`, `settledAt`) and, when switched on, one ledger expense per settlement.

**Going out.** `PUT /finance/gateway` says for refunds and for payouts (releases, withdrawals, transfers, salaries): `off` (by hand, the
start), `ask` (a person sends each) or `auto` (what is approved goes out on its day). Payouts need a limit for one and for a day. Rules:

- Only owners and admins send, nobody to themselves; what goes by itself is never sent to the person who approved it.
- Amount and payee are read from the record at the moment of sending, under one lock with the day's total.
- One record has one open request (`_gateway_sends`, a unique index); its id is the provider's idempotency key. Without an answer the same
  request is asked about again, never a new one. While it is open nobody can settle the record by hand; after 7 days a person may.
- `processing` stays until the gateway says how it ended. News that comes after a person settled it changes nothing and shows as a warning.
- A request that never left (no gateway connected, refused before sending) puts the record back, and sending by itself rests for 6 hours.
- By itself only accounts that were checked are paid. A release or a salary goes to the checked account of the same person's latest
  withdrawal; without one it stays by hand.
- The full account number travels sealed with `PAYOUT_TRANSIT_KEY` (32 random bytes, base64, the same in Finance and Integrations) for one
  request only. Without the key payouts and account checks stay by hand; refunds work. The events are marked `secret`.

Jobs: `finance.gateway` (each minute: asks about requests without an answer) and `finance.payouts` (every 15 minutes: sends what is due
where that is on, and once a day asks about open failed-payment cases). Collections: `_gateway_settings`, `_gateway_sends`,
`_gateway_payments`, `_settlements`.

| Event | Fields |
| --- | --- |
| `finance.payment-requests.created` | `kind` (refund, payout, account-check, status), `requestId`, `reference`, `paymentId`, `amount` in the smallest unit, `currency`, `purpose`, `last4`, `account` (sealed) |
| answers: `integrations.{refunds,payouts,account-checks}.updated`, `integrations.payment-answers.created` | `source` is `finance.payment-requests:<requestId>`; `sent: false` when it never left |

## Payroll from HR

`hr.payroll-runs.updated`, when its status changes to `approved`, creates a `payroll` record that is `awaiting-release`.
HR sees Finance's decision through its reactions on `finance.payroll.updated`:

- When `status` changes to `released`: the run's status becomes `released` with Finance's `releasedAt`.
- When `status` changes to `returned`: the run goes back to `draft` with Finance's `returnNote`.

When HR takes an approved run back to `draft` before Finance released it, Finance's run becomes `withdrawn` and cannot be
released; HR's next approval puts it back to `awaiting-release` (`salaries::withdraw`).

The person who approved the run in HR (`approvedBy`) cannot also release it, unless nobody else may.

**Salaries.** `hr.payroll-lines.*` is kept in `_payroll_lines`; when the run waits for release each line becomes a
`salaries` record. A line HR holds, or one with nothing to pay or no bank account, starts as `held`. The records and
their events never carry an amount: amounts are only in the answer of `GET /finance/payroll/{id}`, for owners and admins.
Up to 200 salaries move in one request, each checked on its own; nobody marks their own salary.

## Money other portals took

`server/src/intake.rs` writes payments that other portals took into the payment logs, once per payment (by `source`):
`client.payments.*` (an invoice paid in the client portal) and `ecomm.payments.created` (a shop order). A refunded shop
order becomes a refund here too. Money Finance already gave back is never overwritten by a later event.

`ecomm.orders.*` and `ecomm.returns.*` leave one small copy per order and return (`_shop_orders`, `_shop_returns`) for the order
refunds, the cancellations and the reconciling. A refund the shop made finishes the one asked for here, so it counts once. `ecomm.vendor-payouts.created` (the shop pays a seller) makes one partner payout record (`source` `ecomm.vendor-payouts:<id>`): the gross, the commission with the transfer fee, the amount and the shop's number; what becomes of that record goes back to the shop as `finance.payouts.updated`.
Steps of a payment are kept in `_payment_steps`, one per event; notes on differences in `_reconcile_notes`; payout cycles in
`_payee_cycles`; account checks in `_bank_checks`; own figures in `_finance_metrics`; read-only people in `_finance_readers`.

## Records of other portals

`told.rs` keeps one small copy per record in `_told`, made from events: CRM customers (`crm.contacts`), deals and leads, projects
of the Client portal, people of Customers and of the shop, and orders of the shop and of Dine. Names (and the company) are
kept only of customers, deals and projects, which the ledger's form offers; the rest is only counted. An email address,
a phone number or an amount is never kept.

- **Linked expenses:** `relatedRecord` (`customer:…`, `deal:…` or `project:…`) ties a ledger expense to its record. `relatedTo`
  then is the record's name and follows it when it changes. A deleted record can no longer be picked; its expenses stay.
- **Counted figures:** New leads, Leads won, New sign-ups and Orders of a period, shown under "From your other portals" on the
  Startup dashboard. Counting starts with the first event Finance hears; a change against the period before is shown
  only when that period was counted whole.

## Reading a proof of payment

`POST /finance/failed-payments/{id}/proof` (owners and admins) gives AI the proof on the case: pictures, or the text of a PDF. The
model only writes down what it sees (amount, currency, day, references, and whether it says paid). The portal itself compares
that with the case, looks for a payment with the same reference, and answers yes, no or not known for each. Nothing is
saved and nothing is decided. The prompts are `failed-payment.proof.rules` and `failed-payment.proof`; the organization's AI
settings and limits apply.

## Partner commissions

The commission each partner has in the Admin portal (`admin.partners.created` / `.updated`, `commissionPercent`) is copied into the `partner-rates` module. A release asked for a partner (kind partner, the payee email as the partner's) with `gross` and no `commission` takes that share of `gross` as the commission, and the amount is `gross` less it and the tax. A partner without one of its own gets the partner commission of Default deductions when "Use it for partners without a commission of their own" is on (off by default, kept in `_default_commission`, changes are in the history). A row that names its own commission, also 0, and any other kind of payee are left as asked.

## Events for other portals

Every payment record carries `status` and `statusAt` (when it got that status). What follows a record uses the event's
`source`, which names the record it came from:

| Event | Whose | Fields |
| --- | --- | --- |
| `finance.payroll.updated` | `hr.payroll-runs:<id>` | `status` (released, completed, returned), `payOn`, `paymentReference`, `completedAt` |
| `finance.salaries.*` | `hr.payroll-lines:<id>` | `status` (waiting, held, processing, paid, failed), `reference`, `paidAt`, `error`, `holdReason` |
| `finance.payments.*` | `client.payments:<id>`, `ecomm.payments:<id>` | `status`, `reference`, `gatewayPaymentId`, `refundedAmount` |
| `finance.refunds.*` | `finance.failed-payments:<id>` for a claim | `status`, `reference`, `payment`, `paymentReference`, `error` |
| `finance.payouts.*`, `finance.withdrawals.*`, `finance.transfers.*` | the request | `status`, the bank reference, `attempts`, `dueOn` or `paidAt`, why it failed |
| `finance.payouts.*` | the request | also `gross`, `commission`, `tax` (empty when nobody entered them; together they come to what was asked for) and `net`: what the payee gets, the approved amount once there is one |

**Invoices from tracked time.** `tracker.invoice-requests.created` (`client`, `projectName`, `from`, `to`, `hours`, `amount`, `currency`,
`reference`, `askedBy`) makes one draft invoice per request, however often it arrives (`time_invoices.rs`). The address and tax number come
from the customer's last invoice. An amount in another currency is not taken over: the draft says what it was and waits for a price, unless a person wrote a rate down (Exchange rates): then the draft has the amount at the rate of today, and its note names both.

## Rentals

Booking, cut-off, commission, what goes back on a cancellation and the days until a deposit is released by itself are settings. The
hourly job `finance.invoices` also closes rentals that are over by that many days (`rentalAutoReleaseDays`, 1 to 60), 200 per organization
and round, and the deposit goes to Refunds. It leaves by itself only where refunds through the gateway are on `auto`. A
rental gives its money back once, also when two people close it at the same moment; a refund that was dropped can be asked for again.

The rental desk counts pieces (`rental_desk.rs`). A rental of a thing takes its pieces from its first day until it is closed: a late
one, and one without a last day, counts as out on every day to come. The last day still counts, so a piece goes out again the day
after. Counting and saving happen under one lock per thing, for the page, the API and the MCP tools alike, so two people who
rent at once never get more than there is, and the stock cannot be set below what is out or booked. When a late one keeps a piece
that is promised to the next renter, the desk says how many are too few. A rental that closed by itself counts as back.
A rental of something that is not on the desk (free text on Rented items) works as before and takes no stock.

## Alerts

`server/src/alerts.rs`: Finance listens to its own record events. A withdrawal requested or failed, a transfer
failed or reversed, a payment release submitted, a payroll run approved by HR, a cancellation refund due, a refund
failed, a failed-payment claim or a submitted expense queues one `alert-messages` record (status `queued`) per enabled
alert rule for that event whose minimum it reaches, once per record and rule. A failed salary raises
`payroll-payout-failed`, without the amount, and the hourly job raises `refund-stuck` for a refund that has waited for
3 days. Communications' reactions on
`finance.alert-messages.created` send them (email and WhatsApp as messages, Slack as Slack messages); the reactions
here on `communications.messages.updated` and `communications.slack-messages.updated` copy the result back.
`order-failed` comes from a shop order that was cancelled after it was paid, once per cancellation.

### Choosing the Slack channel

A rule on the Slack channel is pointed at a channel by choosing it, not by typing a name. `server/src/slack.rs` holds no key: it asks
Integrations for the channels of the connected workspace (`finance.connection-requests.created`, kind `slack.channels`) and hears the
answer on `integrations.connection-answers.created`. `GET /o/{org}/finance/slack/channels` (managers) gives the list and the MCP read
`list_slack_channels` the same. The rule keeps the channel id in `destination` and its name in `destinationName`. Before a rule is
saved its destination is checked against its channel: an email address, a Slack channel (older `#name` values still pass) or a WhatsApp
number with its country code. Without a Slack connection the picker says so and the rest of the rule can still be saved for email and
WhatsApp.

## Web (`web/src`)

One file per page with a `*.test.tsx` next to it. Forms use React Hook Form with Yup schemas (`schemas.ts`, on the shared kit in
`ui/src/forms`): what is wrong shows under its field, and a refusal of the server lands there too. `Field.tsx` is only for
filters. Run the tests with `npx vitest run --root portals/finance/web` from `core/platform`.

## Not here yet

- Credit notes, quotes and a signature image on invoices. The logo is on the link page,
  not in the PDF.
- An invoice in the customer's own currency: every amount is in the organization's currency. Exchange rates are typed in by a
  person, none is fetched each day.
- The wallet is not shown as a debt on the dashboards; Payees and cycles has its total.
- A salary goes through the gateway only when Finance knows a checked account of the person: HR keeps the accounts and does not share them.
- A finance manager who is not an owner or admin of the organization: that needs roles per portal in the engine.
- Payouts and account checks need RazorpayX; with Stripe, payments, refunds and settlements work and payouts stay by hand.

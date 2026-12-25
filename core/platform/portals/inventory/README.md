# Inventory portal

`inventory.dashapp.cloud`: what is in stock and where, stock counts, suppliers and purchase orders. Dine takes what the kitchen
used off the stock by itself.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `items`, `stores`, `suppliers` | API | The setup. Stock, average cost, worth and "runs low" of an item are kept by the portal |
| `stock-levels`, `moves`, `purchase-orders`, `purchase-lines`, `supplier-contacts`, `supplier-invoices`, `counts`, `count-lines`, `notices` | extension | Only this portal's routes and events change them |

## Rules

- **Stock** (`server/src/stock.rs`): every change is a movement in one store, one at a time per item. Goods that come in change
  the average cost. The team cannot take out more than there is unless the rules allow it; other portals can, because they used
  it already. A record of another portal changes stock once, however often it is told.
- **Buying** (`buying.rs`): `draft`, `sent`, `partly`, `received`; or `cancelled`. Goods come in parts, at the price of the bill.
  "Order what runs low" makes one draft per supplier for items below their limit that are not on their way. The rules can do it
  every day, and mail the list.
  Prices are without tax; each line has its tax in percent. An order in another currency carries its rate: stock, `received` and
  Finance are in the organization's own. A supplier `onHold` gets no new order, and no draft goes out to them.
- **Suppliers sign in** (`contacts.rs`, `public.rs`) at `/s/<org>`: an owner or admin invites a person, who gets a code by email
  each time (`portal_engine::customer` makes and checks codes and keys). Codes, sessions and the cookie are this portal's own, so
  they are nobody in the Customers portal. An address belongs to one supplier. Every request looks the person up: whoever is removed,
  or whose supplier is not in use, is out at once. They see the orders sent to their supplier, and confirm them with a day and a note.
- **Supplier invoices** (`invoices.rs`): filed with a PDF or picture (at most 10 MB) for an order that was sent. A number is used
  once per supplier, in capital or small letters; only a rejected one may come again and takes the old one's place. Owners and
  admins approve or reject with a reason, which goes out by email.
- **Booked once**: `booked` of an order says what Finance books. `order`: what came, when all of it is here. `invoices`: the
  approved invoices, each by itself, when one was approved before that. An invoice approved after the goods were booked takes that
  expense over: Finance changes its amount to the sum of the invoices (`billed`), and they are paid with it. When Finance paid the
  goods already, an invoice of up to that amount is paid at once and a larger one cannot be approved.
- **Counts** (`count.rs`): one open count per store. The difference is against the stock at the moment an item is counted, so
  people may go on selling. Closing it changes the stock; items without a number stay.

## Team API (`/api/o/{org}/inventory/…`, DashApp sign-in)

| Route | Who |
| --- | --- |
| `GET/PUT settings` | read: members; save: owners, admins |
| `GET stock` `?store=` · `GET stock/{item}` · `POST moves` · `POST transfers` | members |
| `POST orders` · `POST orders/refill` · `GET orders/{id}` · `POST orders/{id}/receive` | members |
| `POST orders/{id}/{send, cancel}` | owners, admins |
| `POST suppliers/{id}/contacts` `{name, email}` · `POST contacts/{id}/{invite, remove}` | owners, admins |
| `POST invoices/{id}/approve` · `POST invoices/{id}/reject` `{reason}` | owners, admins |
| `POST counts` · `GET counts/{id}` · `POST counts/{id}/lines/{line}` `{counted}` | members |
| `POST counts/{id}/{close, cancel}` | owners, admins |

## Suppliers' API (`/api/public/inventory/{org}/…`, no DashApp account)

| Route | What |
| --- | --- |
| `GET` · `POST code` `{email}` · `POST verify` `{email, code}` · `POST logout` | the business, and signing in; an unknown address gets the same answer |
| `GET me` · `GET orders/{id}` · `POST orders/{id}/confirm` `{expectedOn, note}` | their own orders |
| `POST orders/{id}/invoices` `{number, amount, tax, date, dueOn, note, file: {name, data}}` · `GET invoices/{id}/file` | their own invoices; `data` is base64 |

## Events

- Hears `dine.usage.created`: takes the item off the main store. Dine makes an ingredient of every item in the category
  `ingredients` and follows its name, unit and cost.
- Hears `finance.expenses.updated`: an expense made of an order or an invoice was paid.
- Finance books a purchase order as an expense when it is `received`, or its supplier invoices when they are approved (see
  "Booked once"); Communications sends `inventory.notices.created`.

MCP tools: `inventory_*` (`server/src/tools.rs`), with the same rules.

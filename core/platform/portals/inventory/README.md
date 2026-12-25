# Inventory portal

`inventory.dashapp.cloud`: what is in stock and where, stock counts, suppliers and purchase orders. Dine takes what the kitchen
used off the stock by itself.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `items`, `stores`, `suppliers` | API | The setup. Stock, average cost, worth and "runs low" of an item are kept by the portal |
| `stock-levels`, `moves`, `purchase-orders`, `purchase-lines`, `counts`, `count-lines`, `notices` | extension | Only this portal's routes and events change them |

## Rules

- **Stock** (`server/src/stock.rs`): every change is a movement in one store, one at a time per item. Goods that come in change
  the average cost. The team cannot take out more than there is unless the rules allow it; other portals can, because they used
  it already. A record of another portal changes stock once, however often it is told.
- **Buying** (`buying.rs`): `draft`, `sent`, `partly`, `received`; or `cancelled`. Goods come in parts, at the price of the bill.
  "Order what runs low" makes one draft per supplier for items below their limit that are not on their way. The rules can do it
  every day, and mail the list.
- **Counts** (`count.rs`): one open count per store. The difference is against the stock at the moment an item is counted, so
  people may go on selling. Closing it changes the stock; items without a number stay.

## Team API (`/api/o/{org}/inventory/…`, DashApp sign-in)

| Route | Who |
| --- | --- |
| `GET/PUT settings` | read: members; save: owners, admins |
| `GET stock` `?store=` · `GET stock/{item}` · `POST moves` · `POST transfers` | members |
| `POST orders` · `POST orders/refill` · `GET orders/{id}` · `POST orders/{id}/receive` | members |
| `POST orders/{id}/{send, cancel}` | owners, admins |
| `POST counts` · `GET counts/{id}` · `POST counts/{id}/lines/{line}` `{counted}` | members |
| `POST counts/{id}/{close, cancel}` | owners, admins |

## Events

- Hears `dine.usage.created`: takes the item off the main store. Dine makes an ingredient of every item in the category
  `ingredients` and follows its name, unit and cost.
- Finance books a purchase order as an expense when it is `received`; Communications sends `inventory.notices.created`.

MCP tools: `inventory_*` (`server/src/tools.rs`), with the same rules.

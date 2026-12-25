/**
 * Every route and MCP tool of Customers, Dine, Salon and Fleet, for the check that one organization cannot reach another
 * (isolation.ts). `{orders}` is an id of organization A, by the name of its module or of a key in fill.ts; `{our.orders}`
 * is organization B's own. isolation.ts fails when a router or the list of tools has something that is missing here.
 */
import { A } from '../people.ts';
import { HERE, today, tomorrow, type Values } from './portals.ts';
import type { TENANTED } from './fill.ts';

type Tenanted = (typeof TENANTED)[number];
/** The request (or tool), its body (or arguments), and the status when it is not 403, 404 or 422. */
export type Call = readonly [ask: string, body?: Values, status?: number];

/** A list asked for with another organization's id as a filter: allowed, and empty. */
const EMPTY = 200;
const CONFLICT = 409;
/** A picture that is no form at all is refused before anybody is looked up. */
export const NO_FORM = 400;
/** Asks a portal that does not run here and names nothing: only a stranger's try is checked. */
export const ELSEWHERE = 0;
const in3Days = Date.now() + 3 * 86_400_000;
const later = new Date(in3Days).toISOString();
/** Nothing else is booked then: the table is free for its own organization. */
const evenLater = new Date(in3Days + 86_400_000).toISOString();
const one = (dish: string) => [{ dish, quantity: 1 }];
const stops = [
  { kind: 'pickup', name: 'South shop', address: 'South road', ...HERE },
  { kind: 'drop', name: 'South guest', address: 'South road', ...HERE },
];

/** `/api/o/{org}/{portal}/…`: the team, signed in to DashApp. */
export const TEAM: Record<Tenanted, readonly Call[]> = {
  customers: [
    ['GET settings'], ['PUT settings', {}],
    ['GET people/{customers}'], ['GET people/{customers}/phones'],
    ['POST people/{customers}/notes', { text: 'x' }],
    ['POST people/{customers}/points', { points: 5, reason: 'x' }],
    ['POST people/{customers}/rewards', { reward: '{our.rewards}' }],
    ['POST people/{our.customers}/rewards', { reward: '{rewards}' }],
    ['POST people/{customers}/feedback', { rating: 1 }],
    ['POST people/{customers}/merge', { from: '{our.customers}' }],
    ['POST people/{our.customers}/merge', { from: '{customers}' }],
    ['POST sign-ins/{sign-ins}/end', {}],
    ['POST vouchers/{voucher}', { status: 'used' }], ['POST vouchers/{voucher}', { status: 'cancelled' }],
    ['GET segments/{segments}'],
    ['POST segments/{segments}/message', { subject: 'x', text: 'x' }],
    ['POST feedback/{feedback}/answer', { reply: 'x' }],
    ['GET reviews/rules'], ['PUT reviews/rules', {}],
    ['GET reviews/figures'], ['GET reviews/figures?place={places}', undefined, EMPTY],
    ['POST reviews/written', { place: '{places}', stars: 1, day: today() }],
    ['POST reviews/import', { place: '{places}', csv: 'name,stars,review,date' }],
    ['POST reviews/sort', {}, ELSEWHERE],
    ['POST reviews/one/{reviews}/draft', { text: 'x' }], ['POST reviews/one/{reviews}/suggest', {}],
    ['POST reviews/one/{reviews}/reply', { text: 'x' }], ['POST reviews/one/{reviews}/close', {}],
    ['GET review-links'], ['GET google/places', undefined, ELSEWHERE],
    ['POST places/{places}/google', { location: 'x' }], ['POST places/{places}/read', {}],
    ['POST complaints', { place: '{places}', text: 'x' }],
    ['POST complaints/{complaints}', { status: 'working' }],
  ],
  dine: [
    ['GET settings'], ['PUT settings', {}],
    ['GET market'], ['PUT market', { percent: 1 }, 403], ['GET market/statement'], ['GET market/totals', undefined, 403],
    ['GET orders'], ['GET orders?branch={branches}', undefined, EMPTY],
    ['POST orders', { kind: 'dine-in', table: '{tables}', lines: one('{our.dishes}') }],
    ['POST orders', { kind: 'takeaway', branch: '{branches}', lines: one('{our.dishes}') }],
    ['POST orders', { kind: 'takeaway', branch: '{our.branches}', lines: one('{dishes}') }],
    ['POST quote', { kind: 'takeaway', branch: '{branches}', lines: one('{our.dishes}') }],
    ['POST quote', { kind: 'takeaway', branch: '{our.branches}', lines: one('{dishes}') }],
    ['GET orders/{orders}'],
    ['POST orders/{orders}/accept', {}],
    ['POST orders/{orders}/add', { lines: one('{our.dishes}') }],
    ['POST orders/{our.orders}/add', { lines: one('{dishes}') }],
    ['POST orders/{orders}/take-off', { line: '{lines}' }],
    ['POST orders/{our.orders}/take-off', { line: '{lines}' }],
    ['POST orders/{orders}/status', { status: 'cancelled', reason: 'x' }],
    ['POST orders/{orders}/pay', { amount: 1, method: 'cash' }],
    ['POST orders/{orders}/give-back', { amount: 1, method: 'cash' }],
    ['POST orders/{orders}/discount', { amount: 1 }],
    ['POST orders/{orders}/move', { table: '{our.tables}' }],
    ['POST orders/{our.orders}/move', { table: '{tables}' }],
    ['GET menu'], ['POST menu/{dishes}', { available: false }],
    ['GET kitchen'], ['GET kitchen?branch={branches}', undefined, EMPTY],
    ['POST tickets/{tickets}/recall', {}], ['POST tickets/{tickets}/bump', {}],
    ['GET floor'], ['GET floor?branch={branches}', undefined, EMPTY],
    ['POST tables/{tables}', { set: 'cleaning' }], ['POST tables/{tables}', { set: 'answered' }], ['POST tables/{tables}', { set: 'renew' }],
    [`GET free?branch={branches}&day=${tomorrow()}&guests=2`],
    ['POST reservations', { branch: '{branches}', name: 'x', phone: '9000000000', startsAt: later, guests: 2 }],
    ['POST reservations', { branch: '{our.branches}', table: '{tables}', name: 'x', phone: '9000000000', startsAt: evenLater, guests: 2 }, CONFLICT],
    ['POST reservations/{reservations}', { status: 'cancelled' }],
    ...['home', 'kitchen', 'tables', 'cart', 'menu', 'bookings', 'book', 'place', 'take/counter'].map((s) => [`GET screens/${s}`] as const),
    ['GET screens/order/{orders}'], ['GET screens/table/{tables}'], ['GET screens/take/{tables}'], ['GET screens/take/{tables}/{dishes}'],
    ['GET screens/take/{our.tables}/{dishes}'],
    ['POST place', { branch: '{branches}' }],
    [`GET times?branch={branches}&day=${tomorrow()}&guests=2`],
    ['POST cart/lines', { branch: '{branches}', kind: 'takeaway', dish: '{our.dishes}', quantity: 1 }],
    ['POST cart/lines', { branch: '{our.branches}', kind: 'takeaway', dish: '{dishes}', quantity: 1 }, CONFLICT],
    ['POST cart/lines/{cart}', { quantity: 0 }],
    ['POST cart/order', {}],
  ],
  salon: [
    ['GET settings'], ['PUT settings', {}],
    ['GET diary'], ['GET diary?branch={branches}', undefined, EMPTY],
    ['POST slots', { branch: '{our.branches}', day: tomorrow(), services: [{ service: '{services}' }] }],
    ['POST slots', { branch: '{our.branches}', day: tomorrow(), services: [{ service: '{our.services}', staff: '{staff}' }] }],
    ['POST slots', { branch: '{branches}', day: tomorrow(), services: [{ service: '{our.services}' }] }, EMPTY],
    ['POST appointments', { client: '{clients}', branch: '{our.branches}', walkIn: true, services: [{ service: '{our.services}' }] }],
    ['POST appointments', { client: '{our.clients}', branch: '{branches}', walkIn: true, services: [{ service: '{our.services}' }] }],
    ['POST appointments', { client: '{our.clients}', branch: '{our.branches}', walkIn: true, services: [{ service: '{services}' }] }],
    ['POST appointments', { client: '{our.clients}', branch: '{our.branches}', walkIn: true, services: [{ service: '{our.services}', staff: '{staff}' }] }],
    ['GET appointments/{appointments}'],
    ['POST appointments/{appointments}/move', { startsAt: later }],
    ['POST appointments/{our.appointments}/move', { startsAt: later, staff: { '{our.visits}': '{staff}' } }],
    ['POST appointments/{appointments}/status', { status: 'arrived' }],
    ['POST appointments/{appointments}/quote', {}],
    ['POST appointments/{appointments}/checkout', {}],
    ['POST appointments/{appointments}/pay', { amount: 1, method: 'cash' }],
    ['GET clients/{clients}'],
    ['POST packages', { client: '{clients}', plan: '{our.packages}', method: 'cash' }],
    ['POST packages', { client: '{our.clients}', plan: '{packages}', method: 'cash' }],
    ['POST packages/{client-packages}/cancel', {}],
    ['POST memberships', { client: '{clients}', plan: '{our.memberships}', method: 'cash' }],
    ['POST memberships', { client: '{our.clients}', plan: '{memberships}', method: 'cash' }],
    ['POST memberships/{client-memberships}/cancel', {}],
    ['POST commissions/run', { from: today(), until: tomorrow() }],
    ['POST commissions/{commissions}/approve', {}],
    ...['home', `day/${tomorrow()}`, 'clients', 'earnings'].map((s) => [`GET screens/${s}`] as const),
    ['GET screens/visit/{appointments}'], ['GET screens/client/{clients}'],
    ['GET app/clients?q=9876543210'],
    ['POST app/walk-in', { client: '{clients}', branch: '{our.branches}', services: '{our.services}', staff: '' }],
    ['POST app/walk-in', { client: '{our.clients}', branch: '{our.branches}', services: '{our.services}', staff: '{staff}' }],
    ['POST app/visit/{appointments}/tip', { tip: '1', usePackages: false }],
  ],
  fleet: [
    ['GET settings'], ['PUT settings', {}],
    ['GET board'], ['GET map'],
    ['POST quote', { stops }], ['POST jobs', { stops }],
    ['GET jobs/{jobs}'],
    ['POST jobs/{jobs}/assign', { rider: '{our.riders}' }],
    ['POST jobs/{our.jobs}/assign', { rider: '{riders}' }],
    ['POST jobs/{jobs}/offer', {}],
    ['POST jobs/{jobs}/cancel', { why: 'x' }],
    ['POST jobs/{jobs}/again', {}],
    ['POST ride/stops/{stops}/arrive', {}],
    ['POST ride/stops/{stops}', { status: 'failed', why: 'x' }],
    ['POST stops/{stops}', { status: 'failed', why: 'x' }],
    ['POST riders/{riders}/settle', { cashIn: 0 }],
    ['GET ride'], ['POST ride/duty', { on: true }], ['POST ride/place', { ...HERE }],
    ['POST ride/offers/{offers}', { yes: true }],
    ...['home', 'jobs', 'earnings'].map((s) => [`GET screens/${s}`] as const),
    ['GET screens/stop/{stops}'],
  ],
};

/** `/api/public/{portal}/{org}…`: guests. Those of `SIGNED_IN` need the key of an app's customer. */
export const PUBLIC: Record<Tenanted, readonly Call[]> = {
  customers: [
    ['GET '],
    ['POST /code', { phone: '9000000003' }], ['POST /verify', { phone: '9000000003', code: '123456', name: 'x' }, 422],
    ['POST /hop', { from: A.slug }, 401], // with the key of another organization
    ['GET /me'], ['PUT /me', { city: 'x' }],
    ...['profile', 'profile/edit', 'profile/feedback', 'profile/history', 'profile/friends', 'profile/privacy', 'inbox'].map((s) => [`GET /me/screens/${s}`] as const),
    ['POST /me/rewards/{rewards}', {}],
    ['POST /me/feedback', { rating: 5 }],
    ['GET /reviews/{link-code}'], ['POST /reviews/{link-code}/count', { what: 'scans' }], ['POST /reviews/{link-code}/private', { text: 'x' }],
    ['GET /me/inbox'], ['GET /me/inbox/count'], ['POST /me/inbox/read', {}], ['POST /me/inbox/{inbox}/read', {}],
    ['POST /me/friends', { code: '{friend-code}' }],
    ['GET /me/language'], ['PUT /me/language', { language: 'en' }], ['GET /me/visitor'],
    ['PUT /me/push', { token: 'south-phone-'.repeat(4), platform: 'android', app: 'South' }], ['DELETE /me/push'],
    ['POST /me/contact/code', { contact: 'x@south.example' }], ['POST /me/contact', { contact: 'x@south.example', code: '000000' }, 422],
    ['GET /me/photo', undefined, 404], ['DELETE /me/photo'], ['POST /me/new-photo', {}, NO_FORM],
    ['GET /me/copy/my-data.json'],
    ['POST /me/deletion/code', {}], ['POST /me/deletion', { code: '000000' }, 422], ['POST /me/deletion/withdraw', {}, CONFLICT],
    ['POST /me/devices/{sign-ins}/end', {}], ['POST /me/devices/end-others', {}],
    ['POST /me/logout', {}], // last: it ends the session
  ],
  dine: [
    ['GET '], ['GET /menu/{branches}'], ['GET /photo/{photo}'],
    ['POST /quote', { kind: 'takeaway', branch: '{branches}', lines: one('{our.dishes}') }],
    ['POST /quote', { kind: 'takeaway', branch: '{our.branches}', lines: one('{dishes}') }],
    ['GET /table/{code}'], ['POST /table/{code}/orders', { lines: one('{our.dishes}') }],
    ['POST /table/{our.code}/orders', { lines: one('{dishes}') }],
    ['POST /table/{code}/call', { what: 'water' }],
    ['POST /table/{code}/pay/{orders}', {}], ['POST /table/{our.code}/pay/{orders}', {}],
    [`GET /free/{branches}?day=${tomorrow()}&guests=2`],
    ['GET /orders'], ['POST /orders', { kind: 'takeaway', branch: '{branches}', lines: one('{our.dishes}') }],
    ['POST /orders', { kind: 'takeaway', branch: '{our.branches}', lines: one('{dishes}') }],
    ['GET /orders/{orders}'],
    ['POST /orders/{orders}/pay', {}], ['POST /orders/{orders}/cancel', {}], ['POST /orders/{orders}/rate', { rating: 1 }],
    ['GET /reservations'], ['POST /reservations', { branch: '{branches}', startsAt: later, guests: 2 }],
    ['GET /me/screens/menu/{branches}'], ['GET /me/screens/dish/{branches}/{dishes}'], ['GET /me/screens/dish/{our.branches}/{dishes}'],
    ['GET /me/screens/order/{orders}'],
    ...['home', 'cart', 'orders', 'book'].map((s) => [`GET /me/screens/${s}`] as const),
    ['POST /me/cart/lines', { branch: '{branches}', kind: 'takeaway', dish: '{our.dishes}', quantity: 1 }],
    ['POST /me/cart/lines', { branch: '{our.branches}', kind: 'takeaway', dish: '{dishes}', quantity: 1 }, CONFLICT],
    ['POST /me/cart/lines/{guest-cart}', { quantity: 0 }],
    ['POST /me/cart/kind', { kind: 'takeaway' }], ['POST /me/cart/order', { kind: 'takeaway' }],
    ['POST /me/again/{orders}', {}],
    [`GET /me/times?branch={branches}&day=${tomorrow()}&guests=2`],
    ['POST /me/reservations', { branch: '{branches}', startsAt: later, guests: 2 }],
    ['POST /reservations/{reservations}/cancel', {}],
    ['GET /paid'], ['GET /me/find?q=North'], ['POST /me/pay/{orders}', {}],
    ['POST /me/table', { code: '{code}' }], ['POST /me/table/{code}/call', { what: 'water' }], ['POST /me/table-photo', {}, NO_FORM],
  ],
  salon: [
    ...['home', 'book', 'visits'].map((s) => [`GET /me/screens/${s}`] as const),
    ['GET /me/screens/book/{branches}'], ['GET /me/screens/book/{our.branches}/{services}'],
    [`GET /me/screens/book/{our.branches}/{our.services}/${tomorrow()}/{staff}`],
    ['GET /me/screens/visit/{appointments}'], ['GET /me/screens/visit/{appointments}/move'],
    ['POST /me/appointments', { branch: '{branches}', service: '{our.services}', startsAt: later }],
    ['POST /me/appointments', { branch: '{our.branches}', service: '{services}', startsAt: later }],
    ['POST /me/appointments', { branch: '{our.branches}', service: '{our.services}', staff: '{staff}', startsAt: later }],
    ['POST /me/appointments/{appointments}/move', { startsAt: later }],
    ['POST /me/appointments/{appointments}/cancel', {}],
  ],
  fleet: [
    ['GET /track/{track}'],
    ['POST /track/{track}/rate', { rating: 1 }],
  ],
};
/** The public paths that ask for a signed-in customer; the others are pages anybody may open. */
export const SIGNED_IN = /^\/(me|orders|reservations)\b/;
/** Lists restaurants of every organization that chose to be found: one address for all, by design. */
export const SHARED = ['GET /public/dine-market'];

/** The tools of each portal, with their arguments. */
export const TOOLS: Record<Tenanted, readonly Call[]> = {
  customers: [
    ['customers_find', { phone: '9876543210' }, EMPTY],
    ['customers_page', { id: '{customers}' }],
    ['customers_add', { name: 'x', phone: '9000000001' }],
    ['customers_note', { id: '{customers}', text: 'x' }],
    ['customers_points', { id: '{customers}', with: { points: 5, reason: 'x' } }],
    ['customers_redeem', { id: '{customers}', reward: '{our.rewards}' }],
    ['customers_redeem', { id: '{our.customers}', reward: '{rewards}' }],
    ['customers_use_voucher', { code: '{voucher}' }],
    ['customers_merge', { id: '{customers}', from: '{our.customers}' }],
    ['customers_merge', { id: '{our.customers}', from: '{customers}' }],
    ['customers_segment', { id: '{segments}' }],
    ['customers_message_segment', { id: '{segments}', with: { subject: 'x', text: 'x' } }],
    ['customers_take_feedback', { id: '{customers}', with: { rating: 1 } }],
    ['customers_answer_feedback', { id: '{feedback}', with: { reply: 'x' } }],
    ['customers_review_figures', { place: '{places}' }, EMPTY], ['customers_review_figures', {}], ['customers_review_links', {}],
    ['customers_write_review', { place: '{places}', stars: 1, day: today() }],
    ['customers_draft_review_reply', { id: '{reviews}' }], ['customers_reply_to_review', { id: '{reviews}', text: 'x' }],
    ['customers_change_complaint', { id: '{complaints}', with: { status: 'working' } }],
  ],
  dine: [
    ['dine_menu', {}],
    ['dine_dish_available', { id: '{dishes}', available: false }],
    ['dine_orders', { branch: '{branches}' }, EMPTY], ['dine_orders', {}],
    ['dine_order', { id: '{orders}' }],
    ['dine_quote', { kind: 'takeaway', branch: '{branches}', lines: one('{our.dishes}') }],
    ['dine_order_food', { kind: 'dine-in', table: '{tables}', lines: one('{our.dishes}') }],
    ['dine_order_food', { kind: 'takeaway', branch: '{our.branches}', lines: one('{dishes}') }],
    ['dine_accept_order', { id: '{orders}' }],
    ['dine_add_to_order', { id: '{orders}', lines: one('{our.dishes}') }],
    ['dine_add_to_order', { id: '{our.orders}', lines: one('{dishes}') }],
    ['dine_discount', { id: '{orders}', amount: 1 }],
    ['dine_pay', { id: '{orders}', with: { amount: 1, method: 'cash' } }],
    ['dine_give_back', { id: '{orders}', with: { amount: 1, method: 'cash' } }],
    ['dine_order_status', { id: '{orders}', with: { status: 'cancelled', reason: 'x' } }],
    ['dine_kitchen', { branch: '{branches}' }, EMPTY], ['dine_kitchen', {}],
    ['dine_ticket_on', { id: '{tickets}' }],
    ['dine_tables', { branch: '{branches}' }, EMPTY], ['dine_tables', {}],
    ['dine_table_status', { id: '{tables}', status: 'cleaning' }], ['dine_table_status', { id: '{tables}', status: 'answered' }],
    ['dine_free_times', { branch: '{branches}', day: tomorrow(), guests: 2 }],
    ['dine_reserve', { branch: '{branches}', name: 'x', phone: '9000000000', startsAt: later, guests: 2 }],
    ['dine_reservation_status', { id: '{reservations}', status: 'cancelled' }],
  ],
  salon: [
    ['salon_day', { branch: '{branches}' }, EMPTY], ['salon_day', {}],
    ['salon_free_times', { branch: '{our.branches}', day: tomorrow(), services: [{ service: '{services}' }] }],
    ['salon_book', { client: '{clients}', branch: '{our.branches}', walkIn: true, services: [{ service: '{our.services}' }] }],
    ['salon_book', { client: '{our.clients}', branch: '{our.branches}', walkIn: true, services: [{ service: '{our.services}', staff: '{staff}' }] }],
    ['salon_appointment', { id: '{appointments}' }],
    ['salon_move', { id: '{appointments}', with: { startsAt: later } }],
    ['salon_set_status', { id: '{appointments}', with: { status: 'arrived' } }],
    ['salon_quote', { id: '{appointments}', with: {} }],
    ['salon_checkout', { id: '{appointments}', with: {} }],
    ['salon_pay', { id: '{appointments}', with: { amount: 1, method: 'cash' } }],
    ['salon_client', { id: '{clients}' }],
    ['salon_sell_package', { client: '{clients}', plan: '{our.packages}', method: 'cash' }],
    ['salon_sell_package', { client: '{our.clients}', plan: '{packages}', method: 'cash' }],
    ['salon_sell_membership', { client: '{clients}', plan: '{our.memberships}', method: 'cash' }],
    ['salon_sell_membership', { client: '{our.clients}', plan: '{memberships}', method: 'cash' }],
    ['salon_run_commission', { from: today(), until: tomorrow() }],
    ['salon_approve_commission', { id: '{commissions}' }],
  ],
  fleet: [
    ['fleet_board', {}],
    ['fleet_job', { id: '{jobs}' }], ['fleet_track', { id: '{jobs}' }],
    ['fleet_quote', { stops }], ['fleet_deliver', { stops }],
    ['fleet_assign', { id: '{jobs}', rider: '{our.riders}' }],
    ['fleet_assign', { id: '{our.jobs}', rider: '{riders}' }],
    ['fleet_cancel', { id: '{jobs}' }], ['fleet_again', { id: '{jobs}' }],
    ['fleet_finish_stop', { id: '{stops}', proof: { status: 'failed', why: 'x' } }],
    ['fleet_settle', { rider: '{riders}', cashIn: 0 }],
  ],
};

/** The engine's tools that take the id of a record, in one module; and those of things kept beside the records. */
export const recordTools = (module: string, id: string): readonly Call[] => [
  ['get_record', { module, id }],
  ['update_record', { module, id, values: {}, expected_version: 1 }],
  ['delete_record', { module, id, expected_version: 1 }],
  ['restore_record', { module, id }],
];
export const ENGINE_TOOLS: readonly Call[] = [
  ['get_job_status', { id: '{job}' }], ['retry_job', { id: '{job}' }], ['cancel_job', { id: '{job}' }],
  ['revoke_dashboard_link', { link: '{link}' }],
  ['set_member_access', { email: '{member}', readOnly: true }],
];
/** The engine's tools that name no record: they answer about the organization of the connection alone. */
export const PLAIN_TOOLS: Readonly<Record<string, Values>> = {
  whoami: {}, list_organizations: {}, describe_portal: {}, get_org_lists: {}, summary: {}, list_jobs: {}, list_member_access: {},
  list_live_dashboards: {}, get_live_dashboard: { dashboard: 'overview' }, list_dashboard_links: { dashboard: 'overview' },
};

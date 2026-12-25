/**
 * What a business has in all four portals, made with their own routes, so that every kind of record exists in both
 * organizations. The words of one organization never appear in the other: `name` starts everything it writes.
 */
import { definitionOf } from '../portals.ts';
import { createByApi, PIXEL } from '../seed.ts';
import type { Person } from '../server.ts';
import { inLinkOrder } from '../values.ts';
import { until, tomorrow, today, type Id, type Row, type Together, type Values } from './portals.ts';

export const TENANTED = ['customers', 'dine', 'salon', 'fleet'] as const satisfies readonly Id[];
/** Ids and codes by what they are: the modules by their id, and the few keys below. */
export type Ids = Map<string, string>;
type Owner = { who: Person; org: string; name: string; phone: string; session: string };

export async function fill(t: Together, { who, org, name, phone, session }: Owner): Promise<Record<(typeof TENANTED)[number], Ids>> {
  const ids = Object.fromEntries(TENANTED.map((id) => [id, new Map<string, string>()])) as Record<(typeof TENANTED)[number], Ids>;
  const api = (id: Id) => t.as(id, who, org);
  const post = <T = Row>(id: Id, path: string, body: Values = {}, method = 'POST') => api(id).must<T>(method, `/${id}/${path}`, body);
  const make = async (id: (typeof TENANTED)[number], module: string, values: Values) => {
    const made = (await api(id).must<Row>('POST', `/m/${module}`, { values })).id;
    ids[id].set(module, made);
    return made;
  };
  /** A sample record in every other module that people fill in. */
  const rest = async (id: (typeof TENANTED)[number]) => {
    for (const module of inLinkOrder(definitionOf(id).modules)) {
      if (module.writes === 'extension' || ids[id].has(module.id)) continue;
      ids[id].set(module.id, await createByApi(api(id), module, 1, new Map([...ids[id]].map(([m, one]) => [m, [one]])), who.email));
    }
  };
  const guest = <T = Row>(id: Id, path: string, body: Values) => t.done<T>(id, 'POST', path, body, session, org);

  // Customers: points, a voucher bought with them, feedback, and a code on its way to somebody else's phone.
  const { customer } = await t.done<{ customer: Row }>('customers', 'GET', '/me', undefined, session, org);
  ids.customers.set('customers', customer.id);
  const reward = await make('customers', 'rewards', { name: `${name} tea`, points: 1, days: 30, active: true });
  await rest('customers');
  await post('customers', `people/${customer.id}/points`, { points: 50, reason: `${name} gift` });
  ids.customers.set('voucher', String((await post('customers', `people/${customer.id}/rewards`, { reward })).values.code));
  await post('customers', `people/${customer.id}/feedback`, { rating: 5, comment: `${name} is good` });
  // A friend who came with the customer's code, and wants to leave again.
  await post('customers', 'settings', { loyaltyOn: true, referralsOn: true }, 'PUT');
  await t.done('customers', 'GET', '/me/screens/profile/friends', undefined, session, org); // it makes the code
  const code = (await api('customers').must<Row>('GET', `/m/customers/${customer.id}`)).values.referralCode;
  const friendPhone = `${phone.slice(0, -1)}9`;
  const friend = await t.signIn(friendPhone, `${name} friend`, who, org);
  const asFriend = (path: string, body: Values) => t.done('customers', 'POST', path, body, friend, org);
  await asFriend('/me/friends', { code });
  ids.customers.set('friend-code', String(code));
  await asFriend('/me/deletion/code', {});
  await asFriend('/me/deletion', { code: await t.codeFor(friendPhone, who, org) });
  ids.customers.set('inbox', (await t.done<{ items: { id: string }[] }>('customers', 'GET', '/me/inbox', undefined, session, org)).items[0]!.id);
  // What guests say of a place: a review, a complaint, and the link of its QR code.
  const spot = ids.customers.get('places')!;
  await post('customers', 'reviews/written', { place: spot, author: `${name} guest`, stars: 5, text: `${name} was nice`, day: today() });
  await post('customers', 'complaints', { place: spot, text: `${name} was slow` });
  ids.customers.set('link-code', String((await api('customers').must<Row>('GET', `/m/review-links/${ids.customers.get('review-links')}`)).values.code));

  // Dine: an order at the table that the kitchen made and the guest paid a part of, a reservation, and two carts.
  const day = { opens: '00:00', closes: '23:59' };
  const photo = await api('dine').must<{ id: string }>('POST', '/files?module=branches&field=photo', picture());
  ids.dine.set('photo', photo.id);
  const branch = await make('dine', 'branches', { name: `${name} house`, address: `${name} street`, ...day, takes: ['dine-in', 'takeaway', 'delivery'], photo: { id: photo.id } });
  const table = await make('dine', 'tables', { name: `${name} table`, branch, seats: 4, status: 'free' });
  const dish = await make('dine', 'dishes', { name: `${name} rice`, category: 'mains', price: 100, diet: 'veg', station: 'kitchen' });
  const lines = [{ dish, quantity: 1 }];
  ids.dine.set('code', String((await api('dine').must<Row>('GET', `/m/tables/${table}`)).values.code));
  // A choice may be one that every order must make, so it comes with a dish of its own.
  const other = await make('dine', 'dishes', { name: `${name} bread`, category: 'mains', price: 10, diet: 'veg' });
  await rest('dine');
  await make('dine', 'recipes', { label: `${name} recipe`, dish, ingredient: ids.dine.get('ingredients'), quantity: 1 });
  ids.dine.set('dishes', dish).set('bread', other);
  const { order, tickets } = await post<{ order: Row; tickets: Row[] }>('dine', 'orders', { kind: 'dine-in', table, guestName: `${name} guest`, lines });
  for (let step = 0; step < 2; step += 1) await post('dine', `tickets/${tickets[0]!.id}/bump`);
  await post('dine', `orders/${order.id}/pay`, { amount: 1, method: 'cash' });
  await until(`${org} dine knows the customer`, async () => ((await t.app('dine', 'GET', '/me/screens/home', undefined, session, org)).status === 200 ? true : undefined));
  const free = await api('dine').must<{ times: { at: string }[] }>('GET', `/dine/free?branch=${branch}&day=${tomorrow()}&guests=2`);
  await guest('dine', '/reservations', { branch, startsAt: free.times[0]!.at, guests: 2 });
  const chosen = { branch, dish, quantity: 1, kind: 'takeaway' };
  await post('dine', 'cart/lines', chosen);
  await guest('dine', '/me/cart/lines', chosen);
  for (const [key, owner] of [['cart', `team:${who.email}`], ['guest-cart', `guest:${customer.id}`]] as const) {
    const cart = await t.at.dine.db.collection<{ _id: string; lines: { id: string }[] }>('_dine_carts').findOne({ _id: `${org}:${owner}` });
    ids.dine.set(key, cart!.lines[0]!.id);
  }

  // Salon: a visit paid in part, one to come, what a client buys ahead, and the sheet of the month.
  const place = await make('salon', 'branches', { name: `${name} salon`, ...day });
  const level = await make('salon', 'levels', { name: `${name} level`, rank: 1, commissionPercent: 10 });
  const staff = await make('salon', 'staff', { name: `${name} stylist`, email: `stylist@${org}.example`, branch: place, level });
  const service = await make('salon', 'services', { name: `${name} cut`, category: 'hair', minutes: 5, price: 100 });
  const client = { newClient: { name: `${name} client`, phone }, branch: place, services: [{ service, staff }] };
  const { appointment: visit } = await post<{ appointment: Row }>('salon', 'appointments', { ...client, walkIn: true });
  ids.salon.set('clients', String(visit.values.client));
  await rest('salon');
  await post('salon', `appointments/${visit.id}/checkout`, {});
  await post('salon', `appointments/${visit.id}/pay`, { amount: 1, method: 'cash' });
  for (const [kind, sold] of [['packages', 'client-packages'], ['memberships', 'client-memberships']] as const) {
    ids.salon.set(sold, (await post('salon', kind, { client: visit.values.client, plan: ids.salon.get(kind), method: 'cash' })).id);
  }
  const ask = { branch: place, day: tomorrow(), services: client.services };
  const times = await post<{ times: { startsAt: string }[] }>('salon', 'slots', ask);
  const coming = await post<{ appointment: Row; lines: Row[] }>('salon', 'appointments', { ...client, startsAt: times.times.at(-1)!.startsAt });
  ids.salon.set('appointments', coming.appointment.id).set('visits', coming.lines[0]!.id);
  await post('salon', 'commissions/run', { from: today(), until: tomorrow() });

  // Fleet: a delivery that was made and settled, and one a rider has now.
  const rider = await make('fleet', 'riders', { name: `${name} rider`, email: who.email, phone, vehicle: 'bike', active: true });
  await post('fleet', 'ride/duty', { on: true, lat: 26.85, lng: 80.95 });
  const stops = (['pickup', 'drop'] as const).map((kind) => ({ kind, name: `${name} ${kind}`, phone, address: `${name} lane`, lat: 26.85, lng: 80.95 }));
  const send = async () => {
    const { job } = await post<{ job: Row }>('fleet', 'jobs', { reference: `${name} job`, stops });
    return post<{ job: Row; stops: Row[]; offers: Row[] }>('fleet', `jobs/${job.id}/assign`, { rider });
  };
  const made = await send();
  for (const stop of made.stops) await post('fleet', `stops/${stop.id}`, { status: 'done' });
  await post('fleet', `riders/${rider}/settle`, { cashIn: 0 });
  const now = await send();
  ids.fleet.set('jobs', now.job.id).set('stops', now.stops[1]!.id).set('track', String(now.job.values.trackUrl).split('/').at(-1)!);
  await rest('fleet');

  // What the portals wrote by themselves on the way.
  for (const id of TENANTED) {
    for (const module of definitionOf(id).modules) {
      if (ids[id].has(module.id)) continue;
      const { items } = await api(id).must<{ items: Row[] }>('GET', `/m/${module.id}?pageSize=10`);
      if (!items[0]) throw new Error(`${org} has nothing in ${id}.${module.id}`);
      ids[id].set(module.id, items[0].id);
    }
  }
  return ids;
}

function picture(): FormData {
  const form = new FormData();
  form.append('file', new File([PIXEL], 'photo.png', { type: 'image/png' }));
  return form;
}

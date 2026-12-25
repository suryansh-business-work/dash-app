/** Data that a portal's own routes make, for pages the plain module records cannot fill. */
import type { Db } from 'mongodb';
import type { Api } from '../api.ts';
import { B, people } from '../people.ts';

export type SeedContext = { api: Api; db: Db; ids: Map<string, string[]>; owner: string; org: string };
export type ExtraSeed = {
  /** Modules this seed fills itself (their ids go into `ids`). */
  covers?: string[];
  run: (context: SeedContext) => Promise<void>;
};

const mailbox = {
  id: 'm1', name: 'Help desk', provider: 'Gmail', kind: 'gmail', address: 'help@acme.example', state: 'connected', problem: '', reads: true,
  reading: false, lastReadAt: '2026-01-05T09:30:00Z', lastError: '', connectedAt: '2026-01-02T08:00:00Z', added: true,
};
const unread = { ...mailbox, id: 'm2', name: 'Sales', address: 'sales@acme.example', state: 'error', problem: 'Its sign-in is over. Connect it again.', added: false };
const number = {
  id: 'w1', name: 'Acme on WhatsApp', provider: 'WhatsApp Business', works: true, problem: '', isDefault: true,
  balance: { amount: 12.5, currency: 'USD', low: true, at: '2026-01-05T09:30:00Z' }, tells: { number: true, balance: true, status: true },
  templates: { count: 4, at: '2026-01-05T09:30:00Z', error: '', reads: '', writes: '' },
};

const own = { id: 'o1', provider: 'Gmail', address: 'asha@acme.example', state: 'connected', problem: '', connectedAt: '2026-01-02T08:00:00Z', usual: true };
const expired = { ...own, id: 'o2', address: 'asha.sales@acme.example', state: 'error', problem: 'Its sign-in is over. Connect it again.', usual: false };
const channels = [
  { slot: 'email', name: 'Email', state: 'working', message: 'Sends through Resend.', choices: [{ id: 'c1', name: 'Resend', provider: 'Resend', isDefault: true }, { id: 'c2', name: 'Newsletters', provider: 'SendGrid', isDefault: false }] },
  { slot: 'sms', name: 'SMS', state: 'attention', message: 'The last test of Twilio failed.', choices: [] },
  { slot: 'whatsapp', name: 'WhatsApp', state: 'off', message: 'AiSensy is switched off.', choices: [] },
  { slot: 'voice', name: 'Calls', state: 'none', message: 'Nothing is connected.', choices: [] },
];

/** Answers as the Integrations portal would, which does not run here, until the portal's database is gone. */
function answerForIntegrations(db: Db): void {
  const answers = {
    'mailbox.accounts': { items: [mailbox, unread] }, 'whatsapp.accounts': { items: [number] }, 'connections.status': { items: channels },
    'mailbox.own-accounts': { items: [own, expired], apps: [{ id: 'c1', kind: 'gmail', name: 'Gmail' }] },
  };
  const timer = setInterval(() => {
    for (const [kind, answer] of Object.entries(answers)) {
      db.collection('_provider_asks').updateMany({ kind, status: 'queued' }, { $set: { status: 'completed', answer: JSON.stringify(answer) } })
        .catch(() => clearInterval(timer));
    }
  }, 100);
  timer.unref();
}

export const extraSeeds: Readonly<Record<string, ExtraSeed | undefined>> = {
  // The plan of an event and the rule of a repeating one are kept beside the record: only the portal's own routes write them.
  bookings: {
    covers: ['events', 'series'],
    run: async ({ api, ids }) => {
      const on = (days: number) => `${new Date(Date.now() + days * 86_400_000).toISOString().slice(0, 10)}T18:00`;
      const plan = (title: string, days: number) => ({ title, description: 'Bring a mat.', start: on(days), minutes: 60, place: ids.get('places')![0], seats: 12, price: 15, public: true });
      const events: string[] = [];
      for (const [title, days] of [['Evening yoga', 3], ['A longer title that a real person could well type, with many words in it', 5], ['Open day', 8]] as const) {
        events.push((await api.must<{ record: { id: string } }>('POST', '/bookings/events', plan(title, days))).record.id);
      }
      await api.must('POST', `/bookings/events/${events[0]}/publish`, {});
      ids.set('events', events);
      const weekly = { plan: plan('Morning stretch', 4), rule: { every: 'week', interval: 1 }, publish: true };
      ids.set('series', [(await api.must<{ record: { id: string } }>('POST', '/bookings/series', weekly)).record.id]);
    },
  },
  // Payment plans are written as stage lines, and a booking is only made from a cost sheet with its token.
  realstate: {
    covers: ['plans', 'bookings'],
    run: async ({ api, ids }) => {
      const stages = 'On booking | 10 | booking\nWithin 30 days | 40 | days 30\nOn possession | 50 | possession';
      const plan = (await api.must<{ id: string }>('POST', '/m/plans', { values: { name: 'Construction linked', kind: 'construction-linked', stages, active: true } })).id;
      ids.set('plans', [plan]);
      const bookings: string[] = [];
      for (const n of [0, 1]) {
        const quote = await api.must<{ record: { id: string } }>('POST', '/realstate/quotes', { unit: ids.get('units')![n], buyer: ids.get('buyers')![n], plan });
        const token = { amount: 100000, receivedOn: new Date().toISOString().slice(0, 10), mode: 'neft', reference: `UTR${n}`, account: 'collection' };
        bookings.push((await api.must<{ record: { id: string } }>('POST', '/realstate/book', { quote: quote.record.id, token })).record.id);
      }
      ids.set('bookings', bookings);
    },
  },
  // Food orders, kitchen tickets, calls and visits are made only by the counter's table-service routes, with it switched on.
  pos: {
    covers: ['orders', 'tickets', 'requests', 'sessions'],
    run: async ({ api, db, ids }) => {
      const rules = await api.must<Record<string, unknown>>('GET', '/pos/settings');
      await api.must('PUT', '/pos/settings', { ...rules, shopName: 'Corner Cafe', discountLimit: 10, orderLink: '', cashFloat: 0, tableService: true, qrOrdering: true, utcOffset: '' });
      const item = (values: Record<string, unknown>) => api.must<{ id: string }>('POST', '/m/items', { values: { active: true, onMenu: true, ...values } });
      const tea = (await item({ name: 'Masala tea', price: 30, station: 'drinks', variants: 'Small\nLarge | 20', modifiers: 'Honey | 5' })).id;
      const pizza = (await item({ name: 'Margherita', price: 250, station: 'kitchen' })).id;
      const table = (await api.must<{ id: string }>('POST', '/m/tables', { values: { name: 'Window 1', kind: 'table', seats: 4, status: 'free', active: true, x: 20, y: 30 } })).id;
      const dineIn = await api.must<{ id: string }>('POST', '/pos/orders', {
        kind: 'dine-in', table, guestName: 'Ida', guests: 2, lines: [{ item: tea, qty: 2, variant: 'Large', modifiers: ['Honey'], note: 'Less sugar' }, { item: pizza, qty: 1 }],
      });
      await api.must('POST', `/pos/orders/${dineIn.id}/send`, {});
      const takeaway = await api.must<{ id: string }>('POST', '/pos/orders', { kind: 'takeaway', guestName: 'Sam', lines: [{ item: tea, qty: 1 }] });
      ids.set('orders', [dineIn.id, takeaway.id]);
      ids.set('requests', [(await api.must<{ id: string }>('POST', '/pos/requests', { table, kind: 'water', note: 'Two glasses' })).id]);
      const board = await api.must<{ tickets: Array<{ id: string }> }>('GET', '/pos/kitchen');
      ids.set('tickets', board.tickets.map((t) => t.id));
      const visit = await api.must<{ items: Array<{ id: string }> }>('GET', '/m/sessions');
      ids.set('sessions', visit.items.map((v) => v.id));
      // A bill keeps its lines and payments beside its values (the counter writes them); the sample bills have none yet.
      await db.collection('sales').updateMany({}, { $set: { detail: { lines: [], payments: [], change: 0, warnings: [] } } });
    },
  },
  // Mailboxes and WhatsApp numbers are kept by Integrations.
  communications: { run: async ({ db }) => answerForIntegrations(db) },
  // Goals, trainings and documents are only for people on record: organization B, where records.spec.ts works, has its owner.
  hr: {
    run: async ({ db }) => {
      const { email } = people.stranger;
      const now = new Date();
      await db.collection<{ _id: string }>('employees').insertOne({
        _id: 'employee-of-b', orgId: B.slug, values: { name: 'Owner of B', email, employeeCode: 'B-1', status: 'active' },
        createdAt: now, updatedAt: now, createdBy: email, updatedBy: email, version: 1, deletedAt: null, source: null,
      } as { _id: string });
    },
  },
  // The list and the editor need a workflow with a drawing, which only the portal's own route makes.
  workflows: { run: async ({ api }) => { await api.must('POST', '/flows', { template: 'lead-follow-up' }); } },
};

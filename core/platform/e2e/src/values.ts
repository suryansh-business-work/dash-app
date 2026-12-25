/** Realistic values for a module's fields, from its definition: every type, pattern and option list is respected. */
import { people } from './people.ts';
import type { Field, Module } from './portals.ts';

const NAMES = ['Asha Rao', 'Bruno Almeida', 'Chen Li', 'Divya Menon'];
/** The long one shows whether tables, cards and dialogs cope with it on a phone. */
const TITLES = ['Spring launch', 'A longer title that a real person could well type, with many words in it', 'Office move', 'Year-end review'];
const NOTES = 'Called twice, asked for a written offer before Friday.\nSend it to the office address.';
/** Tried in order for a field with a `pattern`; `#` is the record's number. */
const SHAPED = [
  'sample-#', 'SAMPLE_#', 'Sample #', '/sample-#', 'HDFC000123#', 'ABCDE123#F', '123456789#', '12345678901#', '2026-0#', 'EMP-000#', 'SMP#', 'INR', 'EMP', 'en', 'hi',
  '#a1fb8c', '#4a1fb8', 'https://example.com/hooks/#', 'Sample text number # that is long enough', '42000#', '1#', '10:3#', 'example#.com', 'v1.#.0', '192.0.2.#', '2026', '22AAAAA0000A1Z#', 'CVE-2026-1000#',
];

/** The end of something comes after its start. */
const ENDS = /^(end|until|expires|due)/i;
const day = (offset: number) => new Date(Date.now() + offset * 86_400_000).toISOString();

function shaped(field: Field, n: number): string {
  const rule = new RegExp(field.pattern!, 'u');
  const found = SHAPED.map((s) => s.replace('#', String(n))).find((s) => rule.test(s));
  if (!found) throw new Error(`values.ts has no sample that fits ${field.key}'s pattern ${field.pattern}`);
  return found;
}

function text(field: Field, n: number, title: boolean): string {
  const key = field.key.toLowerCase();
  if (/phone/.test(key)) return `+91 98765 4321${n}`;
  if (/recipient/.test(key)) return `person${n}@customer.example`;
  if (key === 'pattern') return 'finance.invoices.#';
  if (title) return `${TITLES[(n - 1) % TITLES.length]} ${n}`;
  if (/name|person|author|customer|contact|payee/.test(key)) return NAMES[(n - 1) % NAMES.length]!;
  if (/^number$/.test(key)) return `+91 98765 4321${n}`;
  if (/city/.test(key)) return ['Pune', 'Lisbon', 'Austin', 'Osaka'][(n - 1) % 4]!;
  if (/month|period/.test(key)) return `2026-${String(n).padStart(2, '0')}`;
  return `${field.label} ${n}`;
}

/** What a special value answers when the field is not the one it is for: the usual value is made. */
const KEEP = Symbol('keep');
/** Fields with a meaning of their own, which the portal's server checks or its page reads: `module.field`. */
const SPECIAL: Readonly<Record<string, (n: number, module: Module) => unknown>> = {
  // Where an alert goes depends on its channel, and the portals list their channels in their own order. A WhatsApp number is digits only.
  'alert-rules.destination': (n, module) => {
    const channels = module.fields.find((f) => f.key === 'channel')!.options!;
    const channel = channels[(n - 1) % channels.length]!.value;
    if (channel === 'email') return `person${n}@customer.example`;
    return channel === 'slack' ? '#support' : '+919876543213';
  },
  // Who gets the notes of a meeting depends on the channel too: email, Slack, WhatsApp.
  'meeting-rules.recipients': (n) => [[`person${n}@customer.example`], ['#sales'], ['+919876543213']][(n - 1) % 3],
  'meeting-rules.atTime': () => '18:30',
  // A Slack answer needs a message there to answer, and nobody writes from the mailbox of another person.
  'slack-messages.thread': () => undefined,
  'messages.sendAs': () => undefined,
  // The video a learning was sent from a device is kept by the Learnings page, which has none here: a made-up key would lead to a video that is not there.
  'learnings.videoFile': () => undefined,
  // A reel's shape is one of the four the studio knows.
  'reels.aspect': (n) => ['9:16', '1:1', '4:5', '16:9'][(n - 1) % 4],
  // Goals, trainings, documents and attendance are the owner's, and HR takes them only for a person on record.
  'employees.email': (n) => (n === 1 ? people.owner.email : `person${n}@customer.example`),
  // Planned work is still to come: the server completes a scheduled window whose end has passed, so its status would change under the test.
  'maintenance.startsAt': (n) => day(n * 3),
  'maintenance.endsAt': (n) => day(n * 3 + 2),
  // An objective moves a number away from where it started.
  'objectives.target': (n) => n + 10,
  'videos.url': (n) => `https://www.youtube.com/watch?v=sample0000${n}`,
  // A visit is five minutes or longer, and the pages of Bookings tell times where they happen.
  'services.duration': () => 60,
  // The SHA-256 fingerprint of a signing certificate, and a team at Apple.
  'apps.androidCert': (n) => Array.from({ length: 32 }, () => `A${n % 10}`).join(':'),
  'apps.iosTeam': (n) => `A1B2C3D4E${n % 10}`,
  // Salon: a branch closes after it opens, and a service takes minutes, not seconds.
  'branches.opens': () => '10:00',
  'branches.closes': () => '20:00',
  'fees.rushFrom': () => '18:00',
  'fees.rushUntil': () => '21:00',
  'zones.lat': () => 26.85,
  'zones.lng': () => 80.95,
  'zones.radiusKm': () => 5,
  // Dine: a dish is served all day, and the numbers have limits.
  'dishes.from': () => undefined,
  'dishes.until': () => undefined,
  'dishes.branches': () => undefined,
  'recipes.quantity': () => 0.1,
  'services.minutes': (n) => 15 * n,
  // Mobile Apps: a colour, and versions of which the oldest that works is not after the newest.
  'apps.color': () => '#4a1fb8',
  'apps.minVersion': () => '1.0.0',
  'apps.latest': () => '1.1.0',
  'places.timeZone': () => 'Europe/Lisbon',
  'bookings.timeZone': () => 'Europe/Lisbon',
  'enrollments.history': () => JSON.stringify([{ at: day(-2), kind: 'enrolled', step: 0, text: 'Enrolled' }]),
  // Realstate: a new unit is on sale in one of the project's towers, buyers are told apart by phone and email, and orders
  // come first (goods received and issued need an approved order and stock).
  'units.status': () => 'available',
  'units.tower': () => 'priority',
  'buyers.email': (n) => `buyer${n}@customer.example`,
  'buyers.partner': () => undefined,
  'purchases.kind': () => 'order',
  'purchases.status': () => 'draft',
  'purchases.order': () => undefined,
  'purchases.items': (n) => `Cement | ${10 * n} | bag | 400 | 18`,
  // A floor plan shows its tables where they are put: side by side.
  'tables.x': (n) => 5 + ((n - 1) % 3) * 30,
  'tables.y': (n) => 15 + Math.floor((n - 1) / 3) * 30,
  // The stages of a payment plan add up to 100 percent.
  // (The test plans of the Tests portal have a list of stages too, which is a choice: it keeps what is made for it.)
  'plans.stages': (_n, module) => (module.fields.find((f) => f.key === 'stages')!.type === 'longtext' ? 'On booking | 20 | booking\nWithin 45 days | 30 | days 45\nOn possession | 50 | possession' : KEEP),
};
/** Fields a form lets out by itself while the portal's server wants them, or another one in their place (a video: its file or its link). */
const WANTED: ReadonlySet<string> = new Set(['meeting-rules.recipients', 'videos.url']);
export const mustFill = (module: Module, field: Field): boolean => !!field.required || WANTED.has(`${module.id}.${field.key}`);
/** A long text that holds JSON for the portal's own screens, as its help says: left out. */
const isJson = (field: Field) => field.type === 'longtext' && /\bJSON\b/.test(field.help ?? '');

/** One value of `field` for the module's record number `n` (from 1); undefined leaves it out. */
export function valueFor(field: Field, n: number, refs: ReadonlyMap<string, string[]>, owner?: string): unknown {
  const option = (shift = 0) => field.options![(n - 1 + shift) % field.options!.length]!.value;
  if (field.pattern && ['text', 'longtext', 'phone', 'url'].includes(field.type)) return shaped(field, n);
  switch (field.type) {
    case 'text': return text(field, n, false);
    case 'longtext': return NOTES;
    case 'email': return owner ?? `person${n}@customer.example`;
    case 'phone': return `+91 98765 4321${n}`;
    case 'url': return `https://example.com/${field.key}/${n}`;
    case 'number': return n;
    case 'currency': return 1250.5 * n;
    case 'date': return day(n * 3 - 12 + (ENDS.test(field.key) ? 2 : 0)).slice(0, 10);
    case 'datetime': return day(n * 3 - 12 + (ENDS.test(field.key) ? 2 : 0));
    case 'boolean': return n % 2 === 1;
    case 'tags': return ['priority', `batch ${n}`];
    case 'select': return option();
    case 'multiselect': return field.options!.length > 1 ? [option(), option(1)] : [option()];
    case 'ref': {
      const ids = refs.get(field.module!) ?? [];
      return ids[(n - 1) % Math.max(1, ids.length)];
    }
    default: return undefined; // file: uploaded first, see seed.ts
  }
}

/** Every field of record `n`; `only: 'required'` keeps the ones a form must have. */
export function recordValues(module: Module, n: number, refs: ReadonlyMap<string, string[]>, options: { owner?: string; only?: 'required' } = {}): Record<string, unknown> {
  const values: Record<string, unknown> = {};
  // The records are the owner's own, unless one person may have only one.
  const ownsOne = module.unique?.some((keys) => keys.length === 1 && keys[0] === module.owner);
  for (const field of module.fields) {
    if (options.only === 'required' && !mustFill(module, field)) continue;
    const special = SPECIAL[`${module.id}.${field.key}`];
    const made = special ? special(n, module) : KEEP;
    if (made !== KEEP) values[field.key] = made;
    if (made !== KEEP || isJson(field)) continue;
    const owner = field.key === module.owner && (n === 1 || !ownsOne) ? options.owner : undefined;
    const title = field.key === module.titleField && field.type === 'text' && !field.pattern;
    const value = title ? text(field, n, true) : valueFor(field, n, refs, owner);
    if (value !== undefined) values[field.key] = value;
  }
  return values;
}

/** Modules in an order where a record's links already exist. */
export function inLinkOrder(modules: readonly Module[]): Module[] {
  const done: Module[] = [];
  const visit = (module: Module, path: string[]) => {
    if (done.includes(module) || path.includes(module.id)) return;
    for (const field of module.fields) {
      const target = field.type === 'ref' ? modules.find((m) => m.id === field.module) : undefined;
      if (target) visit(target, [...path, module.id]);
    }
    done.push(module);
  };
  modules.forEach((module) => visit(module, []));
  return done;
}

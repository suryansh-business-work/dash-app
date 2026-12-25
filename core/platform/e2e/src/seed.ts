/**
 * Fills a fresh portal: two organizations with their people, and records in every module.
 *
 * - Organizations and members belong to the super-admin. With RabbitMQ they arrive as in production, by
 *   `superadmin.*` events. Without it the portal has events off, and this file writes the documents that the event
 *   handler (`tenancy::apply_org`, `apply_member` in engine/src/tenancy.rs) would have written.
 * - Records of ordinary modules go through the API. A module whose records only the portal's own code writes
 *   (`"writes": "extension"`) gets its records from the portal's own routes where `seeds/<id>.ts` uses them, and
 *   otherwise as documents in the shape of `Records::create` (engine/src/records.rs).
 *
 * This lives only here: the portals have no test-only way in.
 */
import { randomUUID } from 'node:crypto';
import { connect } from 'amqplib';
import { Api } from './api.ts';
import { A, B, people } from './people.ts';
import type { Definition, Module } from './portals.ts';
import { AMQP_URL, type PortalServer } from './server.ts';
import { extraSeeds } from './seeds/index.ts';
import { inLinkOrder, recordValues } from './values.ts';

export const RECORDS_EACH = 3;
const EXCHANGE = 'dashapp.events';
/** A 1x1 PNG. */
export const PIXEL = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');

/** The first bytes of an MP4, by which the portals know one. */
const FILM = Buffer.from([0, 0, 0, 20, ...Buffer.from('ftypisom'), 0, 0, 2, 0, ...Buffer.from('isom')]);

/** A small file of a kind the field takes. */
function sample(accept: readonly string[] = ['image/*']): File {
  if (accept.some((a) => a.startsWith('image/'))) return new File([PIXEL], 'photo.png', { type: 'image/png' });
  if (accept.includes('video/mp4')) return new File([FILM], 'film.mp4', { type: 'video/mp4' });
  return new File(['%PDF-1.4\n%%EOF\n'], 'paper.pdf', { type: 'application/pdf' });
}

type Member = { org: string; email: string; role: 'owner' | 'admin' | 'member'; portals: string[] };
type StoredRecord = { _id: string };

const otherPortal = (id: string) => (id === 'crm' ? 'hr' : 'crm');

const members = (portal: string): Member[] => [
  { org: A.slug, email: people.owner.email, role: 'owner', portals: [] },
  { org: A.slug, email: people.member.email, role: 'member', portals: [portal] },
  { org: A.slug, email: people.outsider.email, role: 'member', portals: [otherPortal(portal)] },
  { org: B.slug, email: people.stranger.email, role: 'owner', portals: [] },
];

export async function seedTenantsByEvents(server: PortalServer): Promise<void> {
  const connection = await connect(AMQP_URL!);
  const channel = await connection.createConfirmChannel();
  const send = (type: string, orgId: string, data: object) => {
    const id = randomUUID();
    const envelope = { id, type, source: 'superadmin', orgId, occurredAt: new Date().toISOString(), actor: people.platform.email, hops: 0, data };
    channel.publish(EXCHANGE, type, Buffer.from(JSON.stringify(envelope)), { contentType: 'application/json', persistent: true, messageId: id });
  };
  const version = Date.now();
  for (const org of [A, B]) send('superadmin.org.upserted', org.slug, { ...org, status: 'active', version, logo: null });
  for (const member of members(server.id)) send('superadmin.member.upserted', member.org, { ...member, version });
  await channel.waitForConfirms();
  await connection.close();
  const deadline = Date.now() + 20_000;
  while (await server.db.collection('_members').countDocuments({ org: { $in: [A.slug, B.slug] } }) < members(server.id).length) {
    if (Date.now() > deadline) throw new Error(`the ${server.id} portal did not take the organizations from RabbitMQ:\n${server.log()}`);
    await new Promise((done) => setTimeout(done, 50));
  }
}

async function seedTenantsAsDocuments(server: PortalServer): Promise<void> {
  const version = 1;
  await server.db.collection<StoredRecord>('_orgs').insertMany([A, B].map(({ slug, name }) => ({ _id: slug, name, status: 'active', version, logo: null })));
  await server.db.collection<StoredRecord>('_members').insertMany(members(server.id).map((m) => ({ _id: `${m.org}|${m.email}`, ...m, version })));
}

async function uploadFiles(api: Api, module: Module, values: Record<string, unknown>): Promise<void> {
  for (const field of module.fields.filter((f) => f.type === 'file')) {
    const form = new FormData();
    form.append('file', sample(field.accept));
    const stored = await api.must<{ id: string }>('POST', `/files?module=${module.id}&field=${field.key}`, form);
    values[field.key] = field.multiple ? [{ id: stored.id }] : { id: stored.id };
  }
}

/**
 * A record through the API. A rule of the portal may refuse some of the made-up values: then the record goes without
 * them, and at last with only the fields a form must have. A rule on those needs a fitting value in `SPECIAL` in values.ts.
 */
export async function createByApi(api: Api, module: Module, n: number, refs: Map<string, string[]>, owner: string): Promise<string> {
  const full = recordValues(module, n, refs, { owner });
  await uploadFiles(api, module, full);
  const send = () => api.call<{ id: string; fields?: Record<string, string> }>('POST', `/m/${module.id}`, { values: full });
  let answer = await send();
  const refused = () => Object.keys(answer.body.fields ?? {}).filter((key) => key in full && !module.fields.find((f) => f.key === key)?.required);
  while (answer.status === 422 && refused().length) {
    for (const key of refused()) delete full[key];
    answer = await send();
  }
  if (answer.status === 201) return answer.body.id;
  const least = recordValues(module, n, refs, { owner, only: 'required' });
  for (const field of module.fields.filter((f) => f.required && f.type === 'file')) least[field.key] = full[field.key];
  for (const field of module.fields.filter((f) => f.required && f.type === 'select')) least[field.key] = field.options![0]!.value;
  const second = await api.call<{ id: string }>('POST', `/m/${module.id}`, { values: least });
  if (second.status === 201) return second.body.id;
  throw new Error(`${module.id} refuses the seeded record: ${JSON.stringify(answer.body)}, and with fewer fields: ${JSON.stringify(second.body)}`);
}

async function createAsDocument(server: PortalServer, org: string, module: Module, n: number, refs: Map<string, string[]>, owner: string): Promise<string> {
  const _id = randomUUID().replaceAll('-', '');
  const now = new Date(Date.now() - n * 3_600_000);
  const values = Object.fromEntries(module.fields.map((f) => [f.key, f.defaultValue ?? null]));
  await server.db.collection<StoredRecord>(module.id).insertOne({
    _id, orgId: org, values: { ...values, ...recordValues(module, n, refs, { owner }) },
    createdAt: now, updatedAt: now, createdBy: owner, updatedBy: owner, version: 1, deletedAt: null, source: null,
  } as StoredRecord);
  return _id;
}

/** Records of organization A, by module: their ids. */
export type Seeded = ReadonlyMap<string, string[]>;

/**
 * `refused`: modules whose rules do not take our sample values. One failed test names them (pages.spec.ts); their pages
 * are still tested, with the same records written as documents.
 */
export async function seed(server: PortalServer, definition: Definition): Promise<{ ids: Seeded; refused: string[] }> {
  await (AMQP_URL ? seedTenantsByEvents(server) : seedTenantsAsDocuments(server));
  const api = new Api(server.url, A.slug, server.signIn(people.platform));
  const ids = new Map<string, string[]>();
  const refused: string[] = [];
  const extra = extraSeeds[definition.id];
  const skip = new Set(extra?.covers ?? []);
  for (const module of inLinkOrder(definition.modules)) {
    if (skip.has(module.id)) continue;
    const made: string[] = [];
    ids.set(module.id, made);
    const asDocument = (n: number) => createAsDocument(server, A.slug, module, n, ids, people.owner.email);
    for (let n = 1; n <= RECORDS_EACH; n += 1) {
      made.push(module.writes === 'extension' ? await asDocument(n) : await createByApi(api, module, n, ids, people.owner.email).catch((error: Error) => {
        refused.push(error.message);
        return asDocument(n);
      }));
    }
  }
  await extra?.run({ api, db: server.db, ids, owner: people.owner.email, org: A.slug });
  return { ids, refused };
}

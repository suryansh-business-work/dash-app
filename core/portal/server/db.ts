import { MongoClient, type Db } from 'mongodb';
import { migrateIntegrationDefaults, migrateLegacyIntegrations } from './migrate.ts';
import { HttpError } from './validate.ts';

export const MONGODB_URI =
  process.env.PORTAL_MONGODB_URI ?? 'mongodb://127.0.0.1:27017/standards-portal?replicaSet=rs0&directConnection=true&retryWrites=true&w=majority';

const RETRY_MS = 5000;
let database: Db | null = null;
let mongoClient: MongoClient | null = null;
let lastError: string | null = null;
const connectedListeners: Array<() => void> = [];

/** Runs `listener` every time the database (re)connects, and now when it is already connected. */
export function onDbConnected(listener: () => void): void {
  connectedListeners.push(listener);
  if (database) listener();
}

export type DbStatus = { connected: boolean; error: string | null };

async function ensureCollections(db: Db): Promise<void> {
  const existing = new Set((await db.listCollections({}, { nameOnly: true }).toArray()).map((c) => c.name));
  if (!existing.has('users')) {
    await db.createCollection('users', {
      validator: {
        $jsonSchema: {
          bsonType: 'object',
          required: ['name', 'email', 'passwordHash', 'createdAt', 'updatedAt'],
          properties: {
            name: { bsonType: 'string', minLength: 1, maxLength: 80 },
            email: { bsonType: 'string', maxLength: 254 },
            passwordHash: { bsonType: 'string' },
            createdAt: { bsonType: 'date' },
            updatedAt: { bsonType: 'date' },
          },
        },
      },
    });
  }
  if (!existing.has('sessions')) await db.createCollection('sessions');
  await Promise.all([
    db.collection('users').createIndexes([{ key: { email: 1 }, unique: true }]),
    db.collection('sessions').createIndexes([
      { key: { tokenHash: 1 }, unique: true },
      { key: { userId: 1 } },
      { key: { expiresAt: 1 }, expireAfterSeconds: 0 },
    ]),
    db.collection('loginEvents').createIndexes([
      { key: { userId: 1, at: -1 } },
      { key: { expiresAt: 1 }, expireAfterSeconds: 0 },
    ]),
    // Links of forgotten passwords (server/passwordReset.ts): gone when they expire.
    db.collection('passwordResets').createIndexes([{ key: { userId: 1 } }, { key: { expiresAt: 1 }, expireAfterSeconds: 0 }]),
    // Accounts (server/account): codes that were sent, the job that deletes accounts, and what people agreed to.
    db.collection('accountChallenges').createIndexes([{ key: { userId: 1 } }, { key: { expiresAt: 1 }, expireAfterSeconds: 0 }]),
    db.collection('accountDeletions').createIndexes([{ key: { status: 1, dueAt: 1 } }]),
    db.collection('accountDeletionRuns').createIndexes([{ key: { at: 1 }, expireAfterSeconds: 365 * 24 * 60 * 60 }]),
    db.collection('accountConsents').createIndexes([{ key: { userId: 1, at: -1 } }]),
    db.collection('accountSecurityLog').createIndexes([{ key: { org: 1, at: -1 } }]),
    // Devices an account was used on (server/account/newDevice.ts), so a new one can be told apart.
    db.collection('accountDevices').createIndexes([{ key: { userId: 1 } }, { key: { expiresAt: 1 }, expireAfterSeconds: 0 }]),
    db.collection('avatars').createIndexes([{ key: { userId: 1 }, unique: true }]),
  ]);
}

/** Connects in the background and keeps retrying, so the portal starts even when MongoDB is down. */
export function connectDb(): void {
  const client = new MongoClient(MONGODB_URI, { serverSelectionTimeoutMS: 4000, appName: 'standards-portal' });
  client
    .connect()
    .then(async () => {
      const db = client.db();
      await ensureCollections(db);
      await db.collection('integrationConfigs').createIndexes([{ key: { scope: 1, scopeId: 1 } }]);
      await migrateLegacyIntegrations(db);
      await migrateIntegrationDefaults(db);
      // Connection test runs, kept 180 days (server/testLog.ts).
      await db.collection('integrationTests').createIndexes([
        { key: { at: 1 }, expireAfterSeconds: 180 * 24 * 60 * 60 },
        { key: { scope: 1, scopeId: 1, integrationId: 1, at: -1 } },
      ]);
      // Integration requests from organization portals (server/platform/requests.ts).
      await db.collection('integrationRequests').createIndexes([{ key: { updatedAt: -1 } }, { key: { status: 1 } }]);
      await db.collection('portalSettings').createIndexes([{ key: { appId: 1 } }]);
      // Organization portals (server/platform/tenants.ts).
      await db.collection('platformMembers').createIndexes([{ key: { email: 1 } }, { key: { org: 1, email: 1 }, unique: true }]);
      await db.collection('platformOrgs').createIndexes([{ key: { 'subscription.plan': 1 }, sparse: true }]);
      await db.collection('platformPayments').createIndexes([{ key: { org: 1, at: -1 } }]);
      await db.collection('platformOrgHistory').createIndexes([{ key: { org: 1, at: -1 } }]);
      await db.collection('platformLoginPages').createIndexes([{ key: { slug: 1 }, unique: true, partialFilterExpression: { slug: { $type: 'string' } } }]);
      await db.collection('platformPortalLooks').createIndexes([{ key: { org: 1 } }]);
      // Access changes asked for in the Admin portal (server/platform/memberChanges.ts).
      await db.collection('platformMemberChanges').createIndexes([{ key: { status: 1, receivedAt: 1 } }, { key: { settledAt: 1 }, expireAfterSeconds: 365 * 24 * 60 * 60 }]);
      // Partners of the organizations, as the Admin portal told (server/platform/partners.ts).
      await db.collection('platformPartners').createIndexes([{ key: { emails: 1 } }, { key: { org: 1 } }]);
      // Who was seen on which day (server/platform/seen.ts): only to tell it once.
      await db.collection('platformMemberSeen').createIndexes([{ key: { at: 1 }, expireAfterSeconds: 3 * 24 * 60 * 60 }]);
      await db.collection('platformOutbox').createIndexes([{ key: { createdAt: 1 } }]);
      mongoClient = client;
      database = db;
      lastError = null;
      console.log('Connected to MongoDB');
      for (const listener of connectedListeners) listener();
    })
    .catch(async (error: unknown) => {
      lastError = error instanceof Error ? error.message : 'Connection failed';
      await client.close().catch(() => undefined);
      setTimeout(connectDb, RETRY_MS);
    });
}

export function getDb(): Db {
  if (!database) throw new HttpError(503, 'The database is not connected. Run "npm run db:start" in core/portal.');
  return database;
}

/** The portal's MongoDB connection. Per-app portal databases on the same server reuse it (server/portals/database.ts). */
export function getClient(): MongoClient {
  if (!mongoClient) throw new HttpError(503, 'The database is not connected. Run "npm run db:start" in core/portal.');
  return mongoClient;
}

export function dbStatus(): DbStatus {
  return { connected: database !== null, error: database ? null : lastError };
}

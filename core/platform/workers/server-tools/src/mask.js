// Runs in the shell of the PRODUCTION database and only reads. Every document leaves it already masked: anything that is not
// known to be harmless is replaced. The same value gets the same mask within one copy, so links between records and
// unique fields keep working; the salt is made here, is different every time and is never told.
// KNOWN: words that come from the portals' own definitions (names of fields, modules, portals, choices of a list).
// SKIP: collections that are not copied.
/* global db, print, process, KNOWN, DATABASE */
const crypto = require('crypto');
const salt = crypto.randomBytes(32);
const known = new Set(KNOWN);
const hash = (v, n) => crypto.createHmac('sha256', salt).update(String(v).trim().toLowerCase()).digest('hex').slice(0, n);
const digits = (v, n) => BigInt(`0x${hash(v, 24)}`).toString().slice(-n).padStart(n, '7');

const SECRET = /token|secret|password|passwd|hash|seal|otp|code|key$|signature|cipher|credential/i;
const PLACE = /^(lat|lng|lon|latitude|longitude|coordinates|accuracy|location|point|geo)$/i;
const NUMBERED = /phone|mobile|whatsapp|account|aadhaar|aadhar|pincode|postal|zip/i;
const BORN = /birth|dob|born|anniversary/i;
const ORG = /^(orgId|org|organization|tenant)$/;
const DAY = /^\d{4}-\d{2}(-\d{2}(T[\d:.]+(Z|[+-]\d{2}:?\d{2})?)?)?$/;
const RANDOM_ID = /^([0-9a-f]{24}|[0-9a-f]{32}|[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12})$/;
const SKIP = /^system\.|^_outbox|^_inbox|^_schedules|^_events$|^_mcp|^_secret|^_vault|^_revoked|^_requests|_audit$|(_files|_blobs)\.(files|chunks)$|\.chunks$|token|secret|unlock|codes$|grants$/;

function text(key, v) {
  if (v === '' || known.has(v)) return v;
  if (ORG.test(key)) return v;
  if (SECRET.test(key)) return hash(v, 24);
  if (BORN.test(key)) return '2000-01-01';
  if (DAY.test(v) || /^\d{2}:\d{2}$/.test(v) || /^-?\d{1,3}(\.\d+)?$/.test(v) || v === 'true' || v === 'false') return v;
  if (/^[^\s@]+@[^\s@]+$/.test(v)) return `u${hash(v, 12)}@example.invalid`;
  if (RANDOM_ID.test(v)) return v;
  if (/^https?:\/\//i.test(v)) return `https://example.invalid/${hash(v, 12)}`;
  if (/^\+?[\d ().-]{6,20}$/.test(v)) return `+910${digits(v.replace(/\D/g, ''), 9)}`;
  return `Text ${hash(v, 8)}`;
}

const name = (k) => (known.has(k) || (/^[$A-Za-z_][\w$-]{0,40}$/.test(k) && !/\d{5}/.test(k)) ? k : `k${hash(k, 12)}`);

function mask(key, v) {
  if (v === null || v === undefined || typeof v === 'boolean') return v;
  if (typeof v === 'string') return text(key, v);
  if (v instanceof Date) return BORN.test(key) ? new Date(946684800000) : v;
  if (typeof v === 'number') return PLACE.test(key) || NUMBERED.test(key) ? 0 : v;
  if (Array.isArray(v)) return v.map((one) => mask(key, one));
  switch (v._bsontype) {
    case 'Double': case 'Int32': case 'Long': case 'Decimal128':
      return PLACE.test(key) || NUMBERED.test(key) ? 0 : v;
    case 'ObjectId': case 'Timestamp': case 'MinKey': case 'MaxKey': return v;
    case undefined: return PLACE.test(key) ? place(v) : whole(v);
    default: return null; // Pictures, files, sealed values, code.
  }
}

// A point on the map keeps its shape, so that its index still takes it, and loses where it is.
const place = (v) => (Array.isArray(v.coordinates) && v.type === 'Point' ? { type: 'Point', coordinates: [0, 0] } : null);
const whole = (o) => Object.fromEntries(Object.entries(o).map(([k, v]) => [name(k), mask(k, v)]));

const source = db.getSiblingDB(DATABASE);
const all = source.getCollectionInfos({ type: 'collection' }).map((c) => c.name).sort();
for (const c of all) {
  if (SKIP.test(c)) { print(`#skip ${JSON.stringify(c)}`); continue; }
  print(`#collection ${JSON.stringify(c)}`);
  let lines = [];
  const rows = source.getCollection(c).find({}, {}, { promoteValues: false });
  while (rows.hasNext()) {
    lines.push(EJSON.stringify(whole(rows.next()), { relaxed: false }));
    if (lines.length === 200) { print(lines.join('\n')); lines = []; }
  }
  if (lines.length > 0) print(lines.join('\n'));
}
print('#end');

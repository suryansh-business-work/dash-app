/**
 * The forms' rules: the same limits and messages the Tech server checks, so a request it would refuse is caught here
 * first.
 */
import { rules, y } from '@dashapp/platform-ui';

const tooLong = (max: number) => `Use at most ${max} characters.`;
const text = (max = 500) => y.string().trim().max(max, tooLong(max)).default('');
/** Text that must say something, with one message for both limits. */
const said = (max: number, message: string) => y.string().trim().required(message).max(max, message);
const flag = y.boolean().default(false);
const list = y.array(y.string().defined()).default([]);

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const ADDRESS = 'Enter an email address like name@example.com.';
const email = (message = ADDRESS) => y.string().trim().matches(EMAIL, { message, excludeEmptyString: true }).default('');
/** The first part of a list typed one to a line that is not what it should be. */
const firstBad = (typed: string, good: RegExp) => typed.split(/[\n,]/).map((s) => s.trim()).filter(Boolean).find((s) => !good.test(s));
const listed = (good: RegExp, what: string) =>
  y.string().default('').test('listed', ({ value }) => `"${firstBad(value as string, good)}" is not ${what}.`, (typed) => !firstBad(typed, good));

/** Email addresses, typed one to a line. */
const people = () => listed(EMAIL, 'an email address');

export const ENVIRONMENTS = ['development', 'staging', 'production'] as const;
export const ENVIRONMENT_LABELS: Record<string, string> = { development: 'Development', staging: 'Staging', production: 'Production' };

// ---- Feature flags ----

const SHARE = 'Use a share from 0 to 100.';
export const flagSchema = y.object({
  key: y.string().trim().lowercase().required('Key is required').max(60, 'Key must be 60 characters or fewer')
    .matches(/^[a-z0-9]+([-_][a-z0-9]+)*$/, { message: 'Key may contain lowercase letters, digits, dashes and underscores', excludeEmptyString: true }),
  name: y.string().trim().required('Name is required').max(120, 'Name must be 120 characters or fewer'),
  description: text(),
  enabled: flag,
  group: rules.textOrNull(),
  rolloutPercent: y.number().typeError(SHARE).required(SHARE).min(0, SHARE).max(100, SHARE),
  environments: list,
  includeEmails: listed(EMAIL, 'an email address'),
  /** Typed with commas or spaces between. */
  includeDomains: y.array(y.string().defined()).transform((_, typed) => String(typed).toLowerCase().split(/[\s,]+/).filter(Boolean)).default([])
    .test('domains', 'Use email domains such as example.com.', (domains) => domains.every((d) => d.replace(/^@/, '').includes('.'))),
  excludeEmails: listed(EMAIL, 'an email address'),
  owner: email('Enter an email address.'),
  removeBy: rules.day(),
  protected: flag,
});

export const evaluateSchema = y.object({ email: email(), environment: text() });

// ---- Rate-limit rules ----

export const SURFACES = ['native', 'mweb', 'portal', 'admin-portal', 'website', 'api', 'server', 'unknown'] as const;
export const CHANNELS = ['graphql', 'rest', 'socket'] as const;
export const KEYS = ['ip', 'user', 'device', 'ip-user', 'api-key', 'system', 'global'] as const;
export const ALGORITHMS = ['fixed-window', 'sliding-window', 'token-bucket'] as const;
export const METHODS = ['get', 'post', 'put', 'patch', 'delete', 'head', 'options'] as const;

const WHOLE = 'Use whole numbers.';
const whole = (min: number, max: number, minMessage: string) => y.number().typeError(WHOLE).required(WHOLE).integer(WHOLE).min(min, minMessage).max(max, `Use at most ${max}.`);

export const ruleSchema = y.object({
  name: y.string().trim().default('').min(3, 'Give the rule a name of at least 3 characters.').max(80, tooLong(80)),
  description: text(400),
  enabled: flag,
  mode: text(),
  priority: whole(0, 10_000, 'Use 0 or more.'),
  surface: text(),
  app: text(40).required('Name the app, or * for every app.'),
  channel: text(),
  audience: text(),
  operations: text(600),
  operationType: text(),
  paths: text(600),
  methods: list,
  keyBy: text(),
  algorithm: text(),
  limit: whole(1, 1_000_000, 'Allow at least 1.'),
  windowSeconds: whole(1, 86_400, 'Allow at least 1.'),
  // "60 a minute with a burst of 20" must not quietly enforce 60.
  burst: whole(0, 1_000_000, 'Use 0 or more.').test('bucket', 'A burst only applies to the token bucket.', (burst, { parent }) => burst === 0 || parent.algorithm === 'token-bucket'),
  blockSeconds: whole(0, 86_400, 'Use 0 or more.'),
  exemptRoles: list,
  exemptIps: text(600),
  message: text(300),
  notifyTeam: flag,
});

/** One request to try against the rules; every part may be left empty. */
export const tryRequestSchema = y.object({ channel: text(), surface: text(), app: text(), operation: text(), path: text(), method: text(), ip: text(), userId: text() });

const MS = 'Use whole milliseconds.';
export const simulateSchema = y.object({
  ruleId: text().required('Pick a rule.'),
  /** Typed with commas or spaces between. */
  offsets: y.array(y.number().typeError(MS).required(MS).integer(MS).min(0, 'Times run from 0 ms.').max(86_400_000, 'Times run up to 86400000 ms.'))
    .transform((_, typed) => String(typed).split(/[\s,]+/).filter(Boolean).map(Number)).default([])
    .min(1, 'Give at least one request time.').max(500, 'Give at most 500 request times.'),
});

// ---- Settings ----

const IP = /^(\d{1,3}(\.\d{1,3}){3}|[0-9a-fA-F:.]*:[0-9a-fA-F:.]*)(\/\d{1,3})?$/;
const addresses = () => listed(IP, 'an IP address or range');
const days = (min: number, max: number, unit = 'days') => rules.whole(min, max, `Use a whole number of ${unit} from ${min} to ${max}.`);

export const rateLimitSettingsSchema = y.object({
  enabled: flag,
  monitorOnly: flag,
  /** Typed with commas between. */
  exemptRoles: y.array(y.string().defined()).transform((_, typed) => String(typed).split(',').map((role) => role.trim()).filter(Boolean)).default([]),
  allowIps: addresses(),
  blockIps: addresses(),
  defaultMessage: text(300).required('Write what a blocked caller is told.'),
  headers: flag,
  logBlocks: flag,
  logDays: days(1, 365),
  alertAfter: days(1, 100_000, 'refusals'),
  portals: flag,
});

export const authSettingsSchema = y.object({
  jwtNoExpiry: flag,
  value: y.number().typeError('Use a whole number.').when('jwtNoExpiry', {
    is: false, then: (value) => value.required('Use 1 or more.').integer('Use a whole number.').min(1, 'Use 1 or more.'),
  }),
  unit: text(),
});

export const deletionSettingsSchema = y.object({
  retentionDays: days(1, 365),
  /** Typed one to a line. */
  places: y.array(y.string().defined()).transform((_, typed) => String(typed).split('\n').map((place) => place.trim()).filter(Boolean)).default([])
    .test('size', 'Use at most 20 places, each of at most 60 characters.', (places) => places.length <= 20 && places.every((place) => place.length <= 60))
    .test('named', 'Name the places customers are kept in first, so nobody is forgotten in one.', (places, { parent }) => places.length > 0 || !parent.autoComplete),
  autoComplete: flag,
  pageTitle: said(80, 'Use from 1 to 80 characters.'),
  pageIntro: text(400),
});

export const itSettingsSchema = y.object({ warnDays: days(1, 180), tell: people() });
export const releaseSettingsSchema = y.object({
  /** Typed one to a line. */
  recipients: people().test('someone', 'Choose who gets the notes first.', (typed, { parent }) => typed.trim() !== '' || !parent.auto),
  auto: flag,
});

export const buildSettingsSchema = y.object({
  enabled: flag,
  channelId: text(40).test('channel', 'Pick the channel first.', (id, { parent }) => id !== '' || !parent.enabled),
  problemChannelId: text(40),
  events: list.test('events', 'Pick at least one thing to tell.', (events, { parent }) => events.length > 0 || !parent.enabled),
});

export const signInSettingsSchema = y.object({ keepDays: days(7, 730), logDays: days(30, 1825), exceptionHours: days(1, 720, 'hours') });

export const backupSettingsSchema = y.object({
  enabled: flag,
  frequency: text(),
  timeOfDay: text().matches(/^([01]?\d|2[0-3]):[0-5]\d$/, 'Use a 24-hour time such as 03:00.'),
  weekday: y.number().required(),
  keepLast: rules.whole(1, 90, 'Keep from 1 to 90 scheduled backups.'),
  utcOffset: text().matches(/^([+-](0\d|1[0-4]):[0-5]\d|Z)$/i, 'Use an offset such as +05:30 or -04:00.'),
});

export const installerSettingsSchema = y.object({ auto: flag, keep: rules.whole(1, 20, 'Keep the installers of 1 to 20 versions.') });

/** A build of the phone apps. No version means the one after the newest. */
export const appBuildSchema = y.object({
  version: text().trim().matches(/^(\d{1,3}\.\d{1,3}\.\d{1,3})?$/, 'Use a version such as 1.2.0.'),
});

/** 0 leaves it to each organization. */
const orNothing = (low: number, high: number, unit: string) => {
  const said = `Use 0 to leave it to each organization, or a whole number from ${low} to ${high} ${unit}.`;
  return y.number().typeError(said).required(said).integer(said).test('range', said, (n) => n === 0 || (n >= low && n <= high));
};
const fullness = () => rules.whole(50, 100, 'Use a whole number from 50 to 100 percent.');
const botName = () => text(60);
export const noteTakerSchema = y.object({
  on: flag,
  /** The portals whose meetings it joins. */
  joins: list,
  names: y.object({ ai: botName(), bookings: botName(), crm: botName(), employee: botName(), tech: botName() }),
  maxActive: orNothing(1, 50, 'meetings'),
  maxMinutes: orNothing(5, 240, 'minutes'),
  maxQueue: orNothing(1, 200, 'meetings'),
  audioRetentionHours: orNothing(1, 720, 'hours'),
  transcriptRetentionDays: orNothing(1, 3650, 'days'),
  segmentSeconds: orNothing(60, 900, 'seconds'),
  aloneMinutes: orNothing(1, 60, 'minutes'),
  cpuLimit: fullness(),
  memoryLimit: fullness(),
  diskLimit: fullness(),
  defaultLanguage: text(),
  consentMessage: text(500),
});

export const statusPageSettingsSchema = y.object({ title: said(80, 'Use from 1 to 80 characters.'), intro: text(400), acceptReports: flag, acceptSubscribers: flag });

/** The Razorpay account. A secret that is stored already may stay empty: it is kept. */
export const paymentsSchema = (stored: { keySecretSet: boolean; webhookSecretSet: boolean }) => {
  const secret = (isStored: boolean, long: string, missing: string) => y.string().trim().default('').max(200, long).test('stored', missing, (typed) => isStored || typed !== '');
  return y.object({
    keyId: y.string().trim().default('').max(60, 'This is too long for a Razorpay key id.').matches(/^rzp_(live|test)_[A-Za-z0-9_]*$/, 'Paste the Key Id from Razorpay → Account & Settings → API Keys (rzp_live_… or rzp_test_…).'),
    keySecret: secret(stored.keySecretSet, 'This is too long for a Razorpay key secret.', 'Paste the Key Secret shown when the key was generated.'),
    webhookSecret: secret(stored.webhookSecretSet, 'Keep the webhook secret under 200 characters.', 'Set a webhook secret in Razorpay → Webhooks and paste it here.'),
    enabled: flag,
  });
};

// ---- Account deletions and verification requests ----

export const deletionRequestSchema = y.object({ email: email().lowercase().required(ADDRESS), name: text(200), reason: text(1000), channel: text() });

/** What a person sends from the public page, and the code that proves the address is theirs. */
export const askDeletionSchema = y.object({ email: email().required(ADDRESS), name: text(200), reason: text(1000), website: y.string().default('') });
export const codeSchema = y.object({ code: y.string().transform((typed: string) => typed.replace(/\D/g, '')).default('').matches(/^\d{6}$/, 'Type the 6 digits from the email.') });

const WHY = 'Say why, in at most 500 characters.';
export const rejectSchema = y.object({ note: text().required('Say why the request is rejected.') });
export const completeSchema = y.object({ note: text(), purgeLog: text(8000) });
export const cancelSchema = y.object({ note: text() });
export const moveSchema = y.object({ date: rules.day().required('Pick a day from today to a year from now.'), reason: said(500, WHY) });
export const decideSchema = y.object({ note: text(300) });

// ---- Status page, incidents and keys ----

export const followUpSchema = y.object({
  title: said(200, 'Say what is to be done, in at most 200 characters.'),
  owner: email(),
  dueDate: rules.day(),
});

export const lookUpSchema = y.object({
  number: y.string().trim().uppercase().required('Type the number of your report.')
    .matches(/^PR(-[A-Z0-9]{4}){3}$/, { message: 'It looks like PR-ABCD-EFGH-JKLM.', excludeEmptyString: true }),
});

/** What a visitor of the status page reports. */
export const reportSchema = y.object({
  summary: said(150, 'Say what is wrong in one line, at most 150 characters.'),
  details: text(4000),
  email: email(),
  service: text(),
  website: y.string().default(''),
});

export const subscribeSchema = y.object({ email: email().required(ADDRESS), website: y.string().default('') });

export const REPORT_STATES = ['open', 'investigating', 'resolved', 'dismissed'] as const;
export const SEVERITIES = ['low', 'medium', 'high', 'critical'] as const;
/** A closed report says what helped, or why nothing was done. */
export const reportMoveSchema = y.object({
  status: text(),
  severity: text(),
  resolution: text(4000).when('status', { is: (status: string) => ['resolved', 'dismissed'].includes(status), then: (words) => words.required('Say what helped, or why nothing is done.') }),
});

export const INCIDENT_STEPS = ['investigating', 'identified', 'monitoring', 'resolved'] as const;
export const updateSchema = y.object({ status: text(), message: said(2000, 'Say what is known, in at most 2000 characters.') });

export const KEY_USES: Record<string, string> = { flags: 'Read feature flags', releases: 'Add releases and app builds', installs: 'Check in devices and ask for updates', 'sign-ins': 'Report sign-ins and ask about exceptions', limits: 'Ask the rate limiter' };
export const keySchema = y.object({ name: said(80, 'Say what it is for, in at most 80 characters.'), use: text() });

// ---- Lists filled from what exists ----

const named = (what: string) => y.string().trim().required(`Name the ${what}.`).max(80, `Name the ${what}, in at most 80 characters.`);
const environment = y.string().oneOf(ENVIRONMENTS).required();
export const manifestSchema = y.object({ project: named('project'), text: y.string().trim().required('Paste the whole file.') });

/** The names in an example file (`NAME=value`, also after `export`), each once; what is behind the = is dropped. */
export const keyNamesIn = (text: string) => [...new Set([...text.matchAll(/^[ \t]*(?:export[ \t]+)?([A-Z][A-Z0-9_]*)[ \t]*=/gm)].map((m) => m[1]!))];
export const keyNamesSchema = y.object({
  service: named('service'),
  environment,
  text: y.string().defined().test('names', 'Paste lines such as DATABASE_URL=, at most 500 names.', (v) => {
    const { length } = keyNamesIn(v);
    return length > 0 && length <= 500;
  }),
  present: y.boolean().defined(),
});
export const compareKeysSchema = y.object({ environment });

// ---- Closed portals ----

export const modeSchema = y.object({
  mode: text(),
  message: text(400),
  startsAt: text(),
  endsAt: text().test('later', 'It ends later than now, and after it starts.', (end, { parent }) => !end || (end > parent.startsAt && new Date(end) > new Date())),
});

// ---- Apps in stores ----

export const PLATFORMS: Record<string, string> = { android: 'Android', ios: 'iPhone and iPad', desktop: 'Desktop' };
export const TRACKS: Record<string, string> = { testing: 'Testers', production: 'Everyone' };
const AS_VERSION = 'Use a version such as 1.4.0.';
const version = () => text(40).matches(/^\d{1,9}(\.\d{1,9}){1,3}([-+].*)?$/, { message: AS_VERSION, excludeEmptyString: true });
const secureLink = () => text().matches(/^https:\/\/\S+$/, { message: 'Use an address that starts with https://.', excludeEmptyString: true });

export const appSchema = y.object({
  name: said(80, 'Give the app a name.'),
  platform: text(),
  identifier: text().matches(/^[\w.-]{3,150}$/, "Use the app's name in its store, such as com.example.shop."),
  storeUrl: secureLink(),
  minimumVersion: version(),
  notice: text(300),
});

export const buildSchema = y.object({
  version: version().required(AS_VERSION),
  number: rules.whole(1, 2_100_000_000, 'Use a whole number from 1.'),
  environment: text(),
  status: text(),
  identifier: text(150),
  commit: text(80),
  url: secureLink(),
  signingExpires: rules.day(),
  notes: text(4000),
});

/** A release for everyone asks for its version once more. */
export const releaseSchema = (versionOf: (build: string) => string | undefined) =>
  y.object({
    build: text().required('Choose one of the builds.'),
    track: text(),
    notes: text(4000),
    accept: flag,
    confirm: text().test('typed', 'Type the version of the build to go on.', (typed, { parent }) => parent.track !== 'production' || typed === versionOf(parent.build)),
  });

const SHARE_OUT = 'Use a whole number from 1 to 99.';
export const moveReleaseSchema = y.object({
  state: text(),
  percent: y.number().typeError(SHARE_OUT).when('state', { is: 'rolling-out', then: (n) => n.required(SHARE_OUT).integer(SHARE_OUT).min(1, SHARE_OUT).max(99, SHARE_OUT) }),
  why: text().when('state', { is: (state: string) => ['rejected', 'halted', 'cancelled'].includes(state), then: (words) => words.required('Say why.') }),
});

// ---- Release notes ----

export const commitsSchema = y.object({ commits: said(20_000, 'Paste the commits, one on each line, at most 20000 characters.'), ai: flag });
export const notesSchema = y.object({
  subject: text(150),
  notes: said(4000, 'Write what is new, in at most 4000 characters.'),
  /** Typed one to a line. */
  to: people().test('someone', 'Choose who gets it.', (typed) => typed.trim() !== ''),
});

// ---- DNS records at the provider ----

export const DNS_TYPES = ['A', 'AAAA', 'CNAME', 'MX', 'TXT', 'NS'] as const;
const TTL = 'Use 1 (automatic) or 30 to 86400 seconds.';
const PRIORITY = 'Use a whole number from 0 to 65535.';

export const dnsRecordSchema = y.object({
  type: y.string().required('Choose a type.').oneOf([...DNS_TYPES], 'Choose a type.'),
  name: y.string().trim().required('Write a name such as @, www or api.').max(253, 'Use at most 253 characters.'),
  content: y.string().trim().required('Write the value.').max(2000, 'Use at most 2000 characters.'),
  ttl: y.number().typeError(TTL).integer(TTL).test('ttl', TTL, (t) => t === undefined || t === 1 || (t >= 30 && t <= 86_400)),
  priority: y.number().typeError(PRIORITY).integer(PRIORITY).min(0, PRIORITY).max(65_535, PRIORITY)
    .test('mail', 'A mail record needs a priority.', (p, { parent }) => parent.type !== 'MX' || p !== undefined),
});

export const dnsConfirmSchema = y.object({
  reason: y.string().trim().required('Say why, in a few words.').min(3, 'Say why, in a few words.').max(500, tooLong(500)),
  confirm: y.boolean().default(false).oneOf([true], 'Tick the box to go on.'),
});

export const dnsMoveSchema = y.object({
  from: y.string().trim().required('Write the id of the connection the records are in now.').max(80, tooLong(80)),
  to: y.string().trim().required('Write the id of the connection they go to.').max(80, tooLong(80)),
});

// ---- Apps in the stores ----

const HTTPS = /^https:\/\/\S+$/;
const PICTURE = 'Use a picture address that starts with https://.';
const CODES = { ios: /^[A-Z]{3}$/, android: /^[A-Z]{2}$/ } as const;
const PLAIN = /^[A-Za-z0-9._-]+(\/[A-Za-z0-9._-]+)*$/;
const CONTACT = ['contactFirstName', 'contactLastName', 'contactEmail', 'contactPhone'] as const;
const codes = (typed: string) => typed.split(/[\s,]+/).map((s) => s.trim().toUpperCase()).filter(Boolean);
/** Every part of the App Review contact, or none of it. */
const contactPart = () =>
  text(100).test('whole', 'Fill in the whole App Review contact, or none of it.', (v, { parent }) => v !== '' || CONTACT.every((k) => parent[k] === ''));

export const storeSettingsSchema = (platform: string) =>
  y.object({
    countries: y.string().oneOf(['all', 'only']).default('all'),
    territories: y.string().default('')
      .test('codes', 'Use the codes of this store, like USA or IND for the App Store and US or IN for Google Play.', (t) => codes(t).every((c) => (platform === 'ios' ? CODES.ios : CODES.android).test(c)))
      .test('some', 'Choose at least one country.', (t, { parent }) => parent.countries === 'all' || codes(t).length > 0),
    distribution: y.string().oneOf(['public', 'custom']).default('public'),
    repo: y.string().trim().default('').matches(/^[A-Za-z0-9._-]+(\/[A-Za-z0-9._-]+)?$/, { message: 'Name the repository like owner/repository.', excludeEmptyString: true }),
    path: y.string().trim().default('').matches(PLAIN, { message: 'Use a folder like fastlane or app/store.', excludeEmptyString: true }),
    ref: y.string().trim().default('').matches(PLAIN, { message: 'Use a branch like main.', excludeEmptyString: true }),
    contactFirstName: contactPart(),
    contactLastName: contactPart(),
    contactEmail: contactPart().matches(EMAIL, { message: ADDRESS, excludeEmptyString: true }),
    contactPhone: contactPart().matches(/^\+[\d ()-]{7,20}$/, { message: 'Use a phone number with its country code, like +14155550100.', excludeEmptyString: true }),
  });

/** The countries typed into the settings, as the server takes them. */
export const countryCodes = codes;

const pictures = y.string().default('').test('pictures', PICTURE, (t) => t.split('\n').map((s) => s.trim()).filter(Boolean).every((s) => HTTPS.test(s)))
  .test('ten', 'Use at most 10 screenshots.', (t) => t.split('\n').filter((s) => s.trim()).length <= 10);

export const storeListingSchema = y.object({
  locale: y.string().trim().required('Use a language like en-US.').matches(/^[a-z]{2,3}(-[A-Za-z0-9]{2,4}){0,2}$/, 'Use a language like en-US.'),
  title: text(30),
  subtitle: text(30),
  shortDescription: text(80),
  description: text(4000),
  keywords: text(100),
  promotionalText: text(170),
  whatsNew: text(4000),
  screenshots: pictures,
  icon: y.string().trim().default('').matches(HTTPS, { message: PICTURE, excludeEmptyString: true }),
  featureGraphic: y.string().trim().default('').matches(HTTPS, { message: PICTURE, excludeEmptyString: true }),
});

export const storeReviewSchema = y.object({ build: y.string().required('Choose a build.') });

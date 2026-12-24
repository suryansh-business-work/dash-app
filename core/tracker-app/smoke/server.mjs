// A small stand-in for the device API (core/platform/portals/tracker/DEVICE_API.md) and the sign-in site, in memory.
// It keeps what the app sends in `seen`, so that a test can look at it.
import { createHash, randomUUID } from 'node:crypto';
import { createServer } from 'node:http';

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const PART_BYTES = 204_800;
const dayOf = (at) => new Date(at).toISOString().slice(0, 10);

const settings = {
  version: 1, intervalMinutes: 0.1, syncMinutes: 0.02, screenshots: { perInterval: 1, random: false, blur: false, maxWidth: 800, quality: 70, sound: false, inApp: true },
  windowTitles: true, webcam: { enabled: false, corner: 'bottom-right' }, idle: { afterSeconds: 300, pauseMinutes: 15 },
  schedule: { enabled: false, days: ['mon', 'tue', 'wed', 'thu', 'fri'], start: '09:00', stop: '18:00' }, location: { enabled: false, everyMinutes: 15, minMeters: 200 },
  offComputer: { enabled: true, maxDaysBack: 30, reasons: [{ value: 'meeting', label: 'Meeting' }, { value: 'visit', label: 'Visit' }] }, deleteScreenshots: { allowed: true, withinMinutes: 60 }, consentName: true, askAttendance: false,
};
const projects = [
  { id: 'p1', name: 'Website', code: 'WEB', client: 'Globex', color: '#1565c0', tasks: [{ id: 't1', title: 'Homepage', mine: true }, { id: 't2', title: 'Search', mine: false }] },
  { id: 'p2', name: 'Support', code: 'SUP', client: '', color: '#067647', tasks: [] },
];
const facts = [
  { key: 'counts', text: 'The number of keys and clicks is counted. What you type is never recorded.' },
  { key: 'screenshots', text: '1 screenshot is taken in each piece of time while you track. You get a message for each one.' },
  { key: 'apps', text: 'The names of the apps and windows in front are recorded.' },
];

export async function fakeServer() {
  const seen = { calls: [], challenge: '', token: '', sessions: new Map(), intervals: new Map(), shots: new Map(), accepted: false, name: '', signedOut: false };
  const state = { presence: { state: 'working', note: '', since: Date.now() }, messages: [], claims: [], notices: [], unread: 0, allowed: true, settings };
  const person = { email: 'ana@acme.example', name: 'Ana Silva', timeZone: 'UTC' };
  const org = { slug: 'acme', name: 'Acme', login: 'acme' };

  const today = () => {
    const now = Date.now();
    const activeMs = 2 * HOUR + [...seen.intervals.values()].reduce((sum, interval) => sum + interval.activeMs, 0);
    return { day: dayOf(now), endsAt: Math.floor(now / DAY + 1) * DAY, targetMs: 8 * HOUR, activeMs, idleMs: 600_000, offComputerMs: 0, present: true, dayOff: null };
  };
  const dayRow = (day) => {
    const now = dayOf(Date.now());
    const weekend = [0, 6].includes(new Date(day).getUTCDay());
    const worked = day > now || weekend ? 0 : (6 + (Number(day.slice(8)) % 4)) * HOUR;
    const status = day > now ? 'future' : day === now ? 'today' : weekend ? 'weekly' : worked >= 8 * HOUR ? 'done' : 'short';
    return { day, status, targetMs: weekend ? 0 : 8 * HOUR, activeMs: worked, offComputerMs: 0, workedMs: worked, idleMs: 600_000, activity: worked ? 92 : null, name: null };
  };
  const settle = (known, items) => items.map((item) => {
    const status = known.has(item.id) ? 'duplicate' : 'stored';
    known.set(item.id, item);
    return { id: item.id, status };
  });
  const shotAnswer = ({ facts: { id, size }, parts }) => {
    const count = Math.ceil(size / PART_BYTES);
    const missing = Array.from({ length: count }, (_, part) => part).filter((part) => !parts.has(part));
    return { id, partBytes: PART_BYTES, missing, done: missing.length === 0 };
  };

  const answers = {
    'POST pair': ({ codeChallenge }) => {
      seen.challenge = codeChallenge;
      const pair = { pairId: randomUUID(), userCode: 'BCDF-2345', verifyUrl: `${base()}/login/acme?next=x`, portalUrl: 'https://tracker.dashapp.cloud/connect' };
      return { ...pair, expiresAt: Date.now() + 600_000, expiresInSeconds: 600, pollSeconds: 1 };
    },
    'POST token': ({ codeVerifier }) => {
      if (createHash('sha256').update(codeVerifier).digest('base64url') !== seen.challenge) return [400, { error: 'No', code: 'bad-verifier' }];
      if (!state.allowed) return { status: 'pending', pollSeconds: 1 };
      seen.token = `dtk_${randomUUID()}`;
      return { status: 'connected', token: seen.token, device: { id: 'd1', name: 'DESK' }, person, org, portalUrl: 'https://tracker.dashapp.cloud/o/acme' };
    },
    'POST heartbeat': ({ clientNow, sessionId }) => {
      const session = seen.sessions.get(sessionId);
      return {
        serverNow: Date.now(), clockOffsetMs: Date.now() - clientNow, person, org,
        mayRecord: seen.accepted ? { ok: true, code: null, message: null } : { ok: false, code: 'consent', message: 'Please read and accept what is recorded.' },
        consent: { version: 'c1', accepted: seen.accepted, acceptedAt: null }, settings: state.settings, today: today(), presence: state.presence,
        session: session ? { id: session.id, endedAt: session.endedAt, endReason: session.endReason } : null,
        projectsVersion: 'v1', notices: state.notices, unreadMessages: state.unread, update: { available: false, required: false, version: null },
      };
    },
    'GET consent': () => ({ version: 'c1', title: 'Before you track time with Acme', text: 'We use tracked time to bill projects.\n\nAsk Lee if something is unclear.', facts, accepted: seen.accepted, acceptedAt: null, nameRequired: true }),
    'POST consent': ({ answer, name }) => {
      seen.accepted = answer === 'accept';
      seen.name = name;
      return { accepted: seen.accepted, acceptedAt: seen.accepted ? Date.now() : null };
    },
    'GET projects': () => ({ version: 'v1', projects, defaultProject: 'p2' }),
    'POST sync': ({ clientNow, sessions, intervals }) => ({ clockOffsetMs: Date.now() - clientNow, sessions: settle(seen.sessions, sessions), intervals: settle(seen.intervals, intervals), today: today() }),
    'POST screenshots': (body) => {
      if (!seen.shots.has(body.id)) seen.shots.set(body.id, { facts: body, parts: new Map() });
      return shotAnswer(seen.shots.get(body.id));
    },
    'GET days': (_, query) => {
      const days = [];
      for (let at = Date.parse(query.get('from')); at <= Date.parse(query.get('to')); at += DAY) days.push(dayRow(dayOf(at)));
      const sum = (key) => days.reduce((total, day) => total + day[key], 0);
      return { days, total: { targetMs: sum('targetMs'), activeMs: sum('activeMs'), offComputerMs: 0, workedMs: sum('workedMs'), idleMs: sum('idleMs'), missingMs: 4 * HOUR, overMs: 0, activity: 92 } };
    },
    'GET day': (_, query) => {
      const start = Date.parse(query.get('day')) + 9 * HOUR;
      const sessions = [{ id: 's1', startedAt: start, endedAt: start + 2 * HOUR, project: 'Website', task: 'Homepage', note: 'New header', activeMs: 1.9 * HOUR, idleMs: 0.1 * HOUR, keys: 4120, clicks: 816 }];
      const screenshots = [1, 2].map((screen) => ({ id: randomUUID(), takenAt: start + 600_000, screen, blurred: screen === 2, webcam: false, activity: 90, deletableUntil: screen === 1 ? Date.now() + HOUR : 0 }));
      return { day: dayRow(query.get('day')), sessions, apps: [{ name: 'Visual Studio Code', ms: 1.4 * HOUR }, { name: 'Browser', ms: 0.5 * HOUR }], screenshots, attendance: null };
    },
    'GET locations': (_, query) => ({ day: query.get('day'), places: [] }),
    'GET notices': () => ({ notices: [] }),
    'GET earnings': () => ({ currency: 'EUR', rate: 20, today: { workedMs: 2 * HOUR, amount: 40 }, month: { workedMs: 107 * HOUR, amount: 2140 } }),
    'GET claims': () => ({ claims: state.claims }),
    'POST claims': (claim) => {
      const kept = { ...claim, projectName: null, taskTitle: null, status: 'pending', decidedBy: null, decisionNote: null };
      state.claims = [kept, ...state.claims];
      return { claim: kept };
    },
    'GET messages': () => ({ messages: state.messages, unread: state.unread }),
    'POST messages': ({ id, text }) => {
      const message = { id, at: Date.now(), from: 'me', name: person.name, text };
      state.messages = [...state.messages, message];
      return { message };
    },
    'POST messages/read': () => {
      state.unread = 0;
      return { unread: 0 };
    },
    'POST presence': (presence) => {
      state.presence = { ...presence, since: Date.now() };
      return { presence: state.presence };
    },
    'POST time-zone': (zone) => zone,
    'GET update': () => ({ available: false, required: false, version: null, minimumVersion: null, notes: null, publishedAt: null, file: null, downloadsUrl: 'https://tracker.dashapp.cloud/downloads' }),
    'POST sign-out': () => {
      seen.signedOut = true;
      return {};
    },
  };

  const standard = { imageUrl: null, imageDarkUrl: null, imageAlt: '', imageSide: 'left', panelTitle: '', panelText: '' };
  const pages = {
    '/api/login-page': standard,
    '/api/login-pages/acme': { ...standard, name: 'Acme', heading: 'Welcome to Acme', text: 'Sign in with your work account.', imageSide: 'right', panelTitle: 'Build things that last', panelText: 'One team, one place.', brandColor: '#ffc107', support: 'help@acme.example' },
  };

  const answer = (method, url, body, headers) => {
    if (pages[url.pathname]) return pages[url.pathname];
    const path = url.pathname.replace('/api/device/', '');
    seen.calls.push({ path: `${method} ${path}`, headers, body });
    const open = ['pair', 'token', 'update'].includes(path);
    if (!open && headers.authorization !== `Bearer ${seen.token}`) return [401, { error: 'You are signed out.', code: 'signed-out' }];
    const part = /^screenshots\/([^/]+)\/parts\/(\d+)$/.exec(path);
    if (part) {
      const shot = seen.shots.get(part[1]);
      shot.parts.set(Number(part[2]), body);
      return shotAnswer(shot);
    }
    const known = answers[`${method} ${path}`];
    return known ? known(body, url.searchParams) : [404, { error: 'Not here', code: 'not-found' }];
  };

  const server = createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const raw = Buffer.concat(chunks);
    const body = String(request.headers['content-type']).includes('json') ? JSON.parse(raw) : raw;
    const result = answer(request.method, new URL(request.url, base()), body, request.headers);
    const [status, value] = Array.isArray(result) ? result : [200, result];
    response.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(value));
  });
  const base = () => `http://localhost:${server.address().port}`;
  await new Promise((done) => server.listen(0, 'localhost', done));
  return { seen, state, url: base(), stop: () => new Promise((done) => { server.close(done); server.closeAllConnections(); }) };
}

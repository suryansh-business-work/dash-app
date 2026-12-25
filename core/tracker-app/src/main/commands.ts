import { isCommand, schemas, type Answer, type Command, type Payload, type Reply } from '../shared/commands.ts';
import { mapOf, supportTarget } from '../shared/links.ts';
import { ApiError, failureOf } from './api/errors.ts';
import type { Machine } from './machine.ts';
import { daysFile } from './daysFile.ts';
import { reasonOf, type Log } from './store/log.ts';
import type { Tracker } from './tracker.ts';

/** What only the program around the tracker can do. */
export type Shell = { quit: () => void; hide: () => void };

export type CommandDeps = { tracker: Tracker; machine: Machine; shell: Shell; log: Log; trackerUrl: string };

type Handlers = { [C in Command]: (payload: Payload<C>) => Promise<Answer<C>> | Answer<C> };

const empty = () => undefined;

function handlers({ tracker, machine, shell, trackerUrl }: CommandDeps): Handlers {
  const { api, signIn, heart, updater } = tracker;
  const links: Record<Payload<'open'>['what'], () => Promise<void>> = {
    verify: () => signIn.openAgain(),
    portal: () => machine.openUrl(signIn.state?.portalUrl || trackerUrl),
    myTime: () => machine.openUrl(`${tracker.signedIn?.portalUrl ?? trackerUrl}/my-time`),
    downloads: () => machine.openUrl(updater.downloadsUrl || `${trackerUrl}/downloads`),
    support: async () => {
      const target = supportTarget(signIn.look?.support ?? '');
      if (target) await machine.openUrl(target);
    },
  };
  return {
    'look.find': async ({ link }) => {
      await signIn.find(link);
      tracker.setPrefs({ login: link });
    },
    'signIn.start': () => signIn.start(tracker.prefs.login),
    'signIn.cancel': () => signIn.cancel(),
    'signIn.openAgain': () => signIn.openAgain(),
    'signOut': () => tracker.signOut(),
    'consent.answer': ({ version, answer, name }) => tracker.answerConsent(version, answer, name),
    'record.start': (work) => tracker.desk.start(work),
    'record.pause': () => tracker.desk.recorder.pause('person'),
    'record.resume': () => tracker.desk.resume(),
    'record.stop': () => tracker.desk.stopByHand(),
    'presence.set': ({ state, note }) => tracker.desk.setPresence(state, note),
    'timeZone.set': async ({ timeZone }) => {
      await api.timeZone(timeZone);
      await heart.beat();
    },
    'time.days': ({ from, to }) => api.days(from, to),
    'time.day': ({ day }) => api.day(day),
    'time.save': async ({ from, to }) => machine.saveFile(`${from}_${to}.csv`, daysFile(await api.days(from, to))),
    'earnings': () => api.earnings(),
    'shot.delete': async ({ id }) => {
      await api.deleteShot(id);
      tracker.desk.forgetShot(id);
    },
    'shot.last': () => tracker.desk.lastShot,
    'shot.picture': async ({ id, size }) => {
      const { type, bytes } = await api.picture(id, size === 'thumb');
      return `data:${type};base64,${bytes.toString('base64')}`;
    },
    'attendance.get': () => api.attendance(),
    'attendance.mark': async ({ status, note, place }) => {
      const fix = place ? await machine.locate() : null;
      await api.markAttendance({ status, note, ...(fix && { place: fix }) });
      // Now the server allows to record.
      await heart.beat();
      return { placed: fix !== null };
    },
    'places.list': async ({ day }) => (await api.keptPlaces(day)).places,
    'place.open': ({ latitude, longitude }) => machine.openUrl(mapOf(latitude, longitude)),
    'claims.list': async () => (await api.claims()).claims,
    'claims.add': (claim) => api.addClaim(claim).then(empty),
    'claims.withdraw': ({ id }) => api.withdrawClaim(id).then(empty),
    'messages.list': () => api.messages(),
    'messages.send': ({ id, text }) => api.sendMessage(id, text).then(empty),
    'messages.read': async ({ upTo }) => heart.setUnread((await api.readMessages(upTo)).unread),
    'notices.list': async ({ before }) => (await api.notices(before)).notices,
    'notice.seen': async ({ id }) => {
      await api.noticeSeen(id);
      heart.dropNotice(id);
    },
    'prefs.set': (change) => tracker.setPrefs(change),
    'permission.open': async ({ kind }) => {
      await machine.openPermission(kind);
      tracker.checkPermissions();
    },
    'permission.check': () => tracker.checkPermissions(),
    'update.check': () => updater.check(),
    'update.download': () => updater.download(),
    'update.install': async () => {
      if (await updater.install()) shell.quit();
    },
    'open': ({ what }) => links[what](),
    'closing.answer': ({ answer }) => {
      tracker.closing = false;
      if (answer === 'background') shell.hide();
      if (answer === 'quit') shell.quit();
    },
    'state': () => tracker.snapshot(),
  };
}

/** Runs a message of a window: an unknown name or a payload that does not fit its schema never reaches the app. */
export function commandRunner(deps: CommandDeps & { onState: () => void }): (command: unknown, payload: unknown) => Promise<Reply> {
  const { tracker, log, onState } = deps;
  const all = handlers(deps);
  return async (command, payload) => {
    if (!isCommand(command) || !schemas[command].isValidSync(payload, { strict: true })) {
      log('command.refused', { command: isCommand(command) ? command : 'unknown' });
      return { ok: false, error: failureOf(new ApiError(400, 'bad-request')) };
    }
    try {
      const value = await (all[command] as (payload: unknown) => unknown)(payload);
      if (command !== 'state') onState();
      return { ok: true, value };
    } catch (error) {
      log('command.failed', { command, reason: reasonOf(error) });
      if (error instanceof ApiError && error.signedOut) tracker.signedOutBy(error);
      onState();
      return { ok: false, error: failureOf(error) };
    }
  };
}

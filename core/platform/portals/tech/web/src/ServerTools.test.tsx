import { mockApi, refused, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { AppBuilds } from './AppBuilds.tsx';
import { Commands } from './Commands.tsx';
import { Containers } from './Containers.tsx';
import { DataClone } from './DataClone.tsx';
import { fill, gone, options, pick, press, TECH } from './fixtures.ts';
import { ServerActivity } from './ServerActivity.tsx';
import { ServerBackups } from './ServerBackups.tsx';
import type { Backup, Container, Job, Ready } from './serverTools.ts';

const T = `${TECH}/server-tools`;
const GB = 1024 ** 3;
const DAY = Date.UTC(2026, 11, 20, 3);
const now: Ready = {
  configured: true, reachable: true, locked: false, databases: ['platform-mongo', 'mongo'],
  store: { files: 2, bytes: 3 * GB, free: 40 * GB, total: 100 * GB },
  staging: { ready: true }, stagingName: 'staging/mongo', stagingPhrase: 'replace staging',
  schedule: { enabled: true, keepLast: 7, nextRunAt: '2026-12-25T03:00:00Z' }, installerRule: { auto: false, keep: 1 },
  history: [{ id: 'h1', what: 'App builds: keep from 5 to 1', by: 'root@dashapp.cloud', at: '2026-12-20T03:00:00Z' }],
};
const job: Job = {
  id: 'j1', kind: 'restore', what: 'portal_crm', status: 'running', stage: 'Putting the data back', by: 'root@dashapp.cloud', reason: 'a mistake',
  startedAt: DAY, finishedAt: 0, done: 3, total: 12, documents: 0, error: '', stopped: ['portal-crm'],
};
const whole: Backup = {
  id: 'b1', source: 'platform-mongo', kind: 'scheduled', status: 'completed', name: '', startedAt: DAY, finishedAt: DAY, bytes: 2 * GB, sha256: 'ab',
  databases: [{ name: 'portal_crm', collections: 3, documents: 1200 }, { name: 'portal_hr', collections: 2, documents: 5 }], by: 'schedule@tech', reason: 'The backup schedule.', error: '', file: true,
};
const sent: Backup = { ...whole, id: 'b2', kind: 'uploaded', name: 'old.archive.gz', databases: [{ name: 'portal_crm', collections: 3, documents: 0 }], reason: '', by: 'root@dashapp.cloud' };
const failed: Backup = { ...whole, id: 'b3', status: 'failed', file: false, databases: [], error: 'The disk is full.' };
const dialog = () => screen.findByRole('dialog');
const row = (name: RegExp) => screen.getByRole('row', { name });

describe('Backups on the server', () => {
  it('shows what is there, and takes, downloads and deletes a backup', async () => {
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/backups`]: { backups: [whole, sent, failed], job: null }, [`POST ${T}/backups`]: { job: 'j1' }, [`POST ${T}/backups/b1/delete`]: { deleted: 'b1' } });
    renderPage(<ServerBackups title="Backups" />, options());
    expect(await screen.findByText('of 100 GB')).toBeInTheDocument();
    expect(screen.getByText('1,205 documents')).toBeInTheDocument();
    expect(screen.getByText('The disk is full.')).toBeInTheDocument();
    expect(within(row(/The disk is full/)).queryByRole('button', { name: 'Restore' })).not.toBeInTheDocument();
    expect(within(row(/2 databases 1,205/)).getByRole('link', { name: 'Download' })).toHaveAttribute('href', `${T}-file/b1`);

    await press(document.body, 'Back up now');
    await press(await dialog(), 'Start');
    expect(await screen.findByText('Say why, in 3 to 300 characters.')).toBeInTheDocument();
    fill(await dialog(), 'Why', 'before the update');
    await pick(await dialog(), 'Database server', 'mongo');
    await press(await dialog(), 'Start');
    await gone();
    expect(api.to(`POST ${T}/backups`)[0]?.body).toEqual({ source: 'mongo', reason: 'before the update' });

    await press(row(/2 databases 1,205/), 'Delete');
    fill(await dialog(), 'Why', 'not needed');
    await press(await dialog(), 'Delete');
    expect(await screen.findByText('The backup is deleted.')).toBeInTheDocument();
    expect(api.to(`POST ${T}/backups/b1/delete`)[0]?.body).toEqual({ reason: 'not needed' });
    await press(row(/2 databases 1,205/), 'Delete');
    await press(await dialog(), 'Cancel');
    await gone();
  });

  it('puts chosen databases back only when the words are typed', async () => {
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/backups`]: { backups: [whole], job: null }, [`POST ${T}/backups/b1/restore`]: { job: 'j1' } });
    renderPage(<ServerBackups title="Backups" />, options());
    await screen.findByText('1,205 documents');
    await press(document.body, 'Restore');
    const box = await dialog();
    await press(box, 'Restore');
    expect(await within(box).findByText('Choose at least one database.')).toBeInTheDocument();
    await userEvent.click(within(box).getByLabelText('portal_crm'));
    expect(await within(box).findByLabelText('Type "portal_crm" to confirm')).toBeInTheDocument();
    await userEvent.click(within(box).getByLabelText('portal_hr'));
    fill(box, 'Why', 'a wrong import');
    fill(box, 'Type "restore 2 databases" to confirm', 'yes');
    await press(box, 'Restore');
    expect(await within(box).findByText('Type "restore 2 databases" to confirm.')).toBeInTheDocument();
    fill(box, 'Type "restore 2 databases" to confirm', 'restore 2 databases');
    await press(box, 'Restore');
    await gone();
    expect(api.to(`POST ${T}/backups/b1/restore`)[0]?.body).toEqual({ databases: ['portal_crm', 'portal_hr'], confirm: 'restore 2 databases', reason: 'a wrong import' });
  });

  it('sends a file in pieces, and says when a piece is refused', async () => {
    const api = mockApi({
      [`GET ${T}`]: now, [`GET ${T}/backups`]: { backups: [], job: null }, [`POST ${T}/uploads`]: { id: 'u1', piece: 4 },
      [`POST ${T}-piece/u1`]: { have: 4 }, [`POST ${T}/uploads/u1/finish`]: { backup: sent },
    });
    renderPage(<ServerBackups title="Backups" />, options());
    expect(await screen.findByText(/No backup yet/)).toBeInTheDocument();
    await press(document.body, 'Send a file');
    const box = await dialog();
    fill(box, 'Why', 'from the old server');
    await press(box, 'Send');
    expect(await within(box).findByText('Pick the file first.')).toBeInTheDocument();
    const file = new File(['0123456789'], 'old.archive.gz');
    const input = box.querySelector('input[type=file]')!;
    fireEvent.change(input, { target: { files: [] } });
    fireEvent.change(input, { target: { files: [file] } });
    expect(await within(box).findByText('old.archive.gz (10 B)')).toBeInTheDocument();
    await press(box, 'Take off old.archive.gz (10 B)');
    fireEvent.change(input, { target: { files: [file] } });

    api.set(`POST ${T}-piece/u1`, refused('The disk has no room for this file.'));
    await press(box, 'Send');
    expect(await within(box).findByText('The disk has no room for this file.')).toBeInTheDocument();
    api.set(`POST ${T}-piece/u1`, new Response('<html>', { status: 502 }));
    await press(box, 'Send');
    expect(await within(box).findByText('A piece of the file did not arrive. Send it again.')).toBeInTheDocument();
    let arrive = (_: unknown) => {};
    api.set(`POST ${T}-piece/u1`, () => new Promise((done) => { arrive = done; }));
    await press(box, 'Send');
    expect(await within(box).findByRole('progressbar', { name: 'Sent' })).toHaveAttribute('aria-valuenow', '0');
    api.set(`POST ${T}-piece/u1`, { have: 4 });
    arrive({ have: 4 });
    await gone();
    expect(api.to(`POST ${T}-piece/u1`).slice(-3).map((c) => c.query.get('at'))).toEqual(['0', '4', '8']);
    expect(api.to(`POST ${T}/uploads/u1/finish`)[0]?.body).toEqual({ source: 'platform-mongo', name: 'old.archive.gz', size: 10, reason: 'from the old server' });
  });

  it('follows the job at work, and warns when the schedule is off', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const off = { ...now, locked: true, store: { files: 0, bytes: 0, free: null, total: null }, schedule: { enabled: false, keepLast: 7, nextRunAt: null } };
    const api = mockApi({ [`GET ${T}`]: off, [`GET ${T}/backups`]: { backups: [whole], job } });
    renderPage(<ServerBackups title="Backups" />, options());
    expect(await screen.findByText('Restore at work')).toBeInTheDocument();
    expect(screen.getByText('3 of 12')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Progress' })).toHaveAttribute('aria-valuenow', '25');
    expect(screen.getByText('Closed until it has ended: portal-crm.')).toBeInTheDocument();
    expect(screen.getByText(/No backup is made by itself/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Unlock' })).toHaveAttribute('href', '/o/acme/secrets');
    expect(screen.getByRole('button', { name: 'Back up now' })).toBeDisabled();
    api.set(`GET ${T}/backups`, { backups: [whole], job: { ...job, kind: 'backup', total: 0, stopped: [] } });
    await vi.advanceTimersByTimeAsync(3100);
    expect(await screen.findByText('Backup at work')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Progress' })).not.toHaveAttribute('aria-valuenow');
    vi.useRealTimers();
  });

  it('says what stands in the way', async () => {
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/backups`]: refused('The database is away.') });
    const { unmount } = renderPage(<ServerBackups title="Backups" />, options());
    expect(await screen.findByText('The database is away.')).toBeInTheDocument();
    unmount();
    // A server without the tools keeps the page it had.
    api.set(`GET ${T}`, { configured: false, reachable: false, locked: false });
    renderPage(<ServerBackups title="Backups" />, options());
    expect(await screen.findByText(/This server has no server tools yet/)).toBeInTheDocument();
    await waitFor(() => expect(api.to(`GET ${TECH}/backups/summary`)).toHaveLength(1));
  });
});

const box: Container = {
  id: 'c1', service: 'portal-crm', image: 'crm:1', state: 'running', running: true, health: 'healthy', startedAt: '2026-12-20T03:00:00Z', finishedAt: null,
  exitCode: null, outOfMemory: false, restarts: 0, guarded: false, own: false, usage: { cpu: 1.5, memory: 40, memoryText: '51MiB / 128MiB' },
};
const down: Container = { ...box, id: 'c2', service: 'portal-hr', running: false, exitCode: 137, outOfMemory: true, usage: null, finishedAt: '2026-12-20T04:00:00Z' };

describe('Containers', () => {
  it('shows each one, and starts, stops and restarts them with a reason', async () => {
    const containers = [
      box, down, { ...down, id: 'c3', service: 'portal-pos', outOfMemory: false, exitCode: 1 }, { ...down, id: 'c4', service: 'portal-dine', exitCode: 0 },
      { ...box, id: 'c5', service: 'rabbitmq', guarded: true, health: 'starting', usage: { cpu: null, memory: null, memoryText: '' } }, { ...box, id: 'c6', service: 'worker-server-tools', own: true, health: 'unhealthy', restarts: 4 },
    ];
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/containers`]: { containers }, [`POST ${T}/containers/portal-crm/stop`]: {}, [`POST ${T}/containers/portal-hr/start`]: refused('It did not start.') });
    renderPage(<Containers title="Containers" />, options());
    expect(await screen.findByText('Stopped: out of memory')).toBeInTheDocument();
    for (const label of ['Up', 'Stopped with code 1', 'Stopped', 'Starting', 'Up, does not answer']) expect(screen.getAllByText(label).length).toBeGreaterThan(0);
    expect(within(row(/rabbitmq/)).queryByRole('button', { name: 'Stop' })).not.toBeInTheDocument();
    expect(within(row(/worker-server-tools/)).getAllByRole('button')).toHaveLength(1);
    await press(row(/portal-crm/), 'Stop');
    fill(await dialog(), 'Why', 'it is stuck');
    await press(await dialog(), 'Stop');
    expect(await screen.findByText('portal-crm is stopped.')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`GET ${T}/containers`)).toHaveLength(2));
    await press(row(/portal-hr/), 'Start');
    fill(await dialog(), 'Why', 'open again');
    await press(await dialog(), 'Start');
    expect(await screen.findByText('It did not start.')).toBeInTheDocument();
    await press(await dialog(), 'Cancel');
    await gone();
    await press(row(/portal-crm/), 'Restart');
    expect(await screen.findByText('It is closed for a few seconds.')).toBeInTheDocument();
  });

  it('opens the last lines of a log', async () => {
    const logs = `GET ${T}/containers/portal-crm/logs`;
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/containers`]: { containers: [box] }, [logs]: { lines: ['one', 'two'] } });
    renderPage(<Containers title="Containers" />, options());
    await screen.findByText('crm:1');
    await press(document.body, 'Log');
    expect(await screen.findByText(/one\s+two/)).toBeInTheDocument();
    api.set(logs, { lines: [] });
    await pick(await dialog(), 'Lines', 'Last 500');
    expect(await screen.findByText('It has said nothing yet.')).toBeInTheDocument();
    expect(api.to(logs).at(-1)?.query.get('tail')).toBe('500');
    api.set(logs, refused('It is gone.'));
    await press(await dialog(), 'Read again');
    expect(await screen.findByText('It is gone.')).toBeInTheDocument();
    await press(await dialog(), 'Close');
    await gone();
  });
});

describe('Commands', () => {
  it('runs one at a press, and asks before one that changes something', async () => {
    const commands = [
      { id: 'disk', label: 'Disk room', about: 'How full it is.', changes: false, line: 'df -h /' },
      { id: 'old-images', label: 'Remove old images', about: 'Images nobody uses.', changes: true, line: 'docker image prune' },
    ];
    const out = { id: 'disk', line: 'df -h /', ok: true, output: '40% used', ms: 1200 };
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/commands`]: { commands }, [`POST ${T}/commands/disk`]: out, [`POST ${T}/commands/old-images`]: { ...out, ok: false, output: '' } });
    renderPage(<Commands title="Commands" />, options());
    await screen.findByText('How full it is.');
    await press(document.body, 'Run Disk room');
    expect(await screen.findByText('40% used')).toBeInTheDocument();
    expect(screen.getByText('df -h / (1.2 s)')).toBeInTheDocument();
    await press(document.body, 'Close');
    expect(screen.queryByText('40% used')).not.toBeInTheDocument();
    api.set(`POST ${T}/commands/disk`, refused('A copy is running.'));
    await press(document.body, 'Run Disk room');
    expect(await screen.findByText('A copy is running.')).toBeInTheDocument();
    await press(document.body, 'Run Remove old images');
    await press(await dialog(), 'Cancel');
    await gone();
    await press(document.body, 'Run Remove old images');
    fill(await dialog(), 'Why', 'the disk is full');
    await press(await dialog(), 'Run');
    expect(await screen.findByText('It said nothing.')).toBeInTheDocument();
    expect(screen.getByText('It did not work')).toBeInTheDocument();
    expect(api.to(`POST ${T}/commands/old-images`)[0]?.body).toEqual({ reason: 'the disk is full' });
  });
});

describe('Data clone', () => {
  it('copies the chosen databases once the words are typed', async () => {
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/backups`]: { backups: [], job: null }, [`GET ${T}/databases/platform-mongo`]: { databases: [{ name: 'portal_crm', bytes: 2048 }] }, [`POST ${T}/clone`]: { job: 'j2' } });
    renderPage(<DataClone title="Data clone" />, options());
    await userEvent.click(await screen.findByLabelText('portal_crm (2 KB)'));
    fill(document.body, 'Why', 'to try the update');
    await press(document.body, 'Replace staging');
    expect(await screen.findByText('Type "replace staging" to confirm.')).toBeInTheDocument();
    fill(document.body, 'Type "replace staging" to confirm', 'replace staging');
    api.set(`GET ${T}/backups`, { backups: [], job: { ...job, kind: 'clone' } });
    await press(document.body, 'Replace staging');
    expect(await screen.findByText('Copy to staging at work')).toBeInTheDocument();
    expect(api.to(`POST ${T}/clone`)[0]?.body).toEqual({ databases: ['portal_crm'], confirm: 'replace staging', reason: 'to try the update' });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Replace staging' })).toBeDisabled());
  });

  it('says when there is nothing to copy, or no staging to copy to', async () => {
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/backups`]: { backups: [], job: null }, [`GET ${T}/databases/platform-mongo`]: { databases: [] } });
    const { unmount } = renderPage(<DataClone title="Data clone" />, options());
    expect(await screen.findByText('Production has no database to copy.')).toBeInTheDocument();
    unmount();
    api.set(`GET ${T}`, { ...now, staging: { ready: false, why: 'No staging database is set up on this server.' } });
    renderPage(<DataClone title="Data clone" />, options());
    expect(await screen.findByText(/No staging database is set up on this server\. To use this page/)).toBeInTheDocument();
  });
});

describe('App builds', () => {
  it('removes old installers and saves how many stay', async () => {
    const versions = [
      { version: '1.3.0', files: 4, bytes: GB, at: DAY, removed: null }, { version: '1.2.0', files: 4, bytes: GB, at: DAY, removed: null },
      { version: '1.1.0', files: 0, bytes: 0, at: 0, removed: { at: DAY, by: 'root@dashapp.cloud', files: 4, bytes: GB } }, { version: '1.0.0', files: 0, bytes: 0, at: 0, removed: null },
    ];
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/installers`]: { configured: true, stray: 1, versions }, [`POST ${T}/installers/tidy`]: {}, [`PUT ${TECH}/settings/installers`]: { settings: {} } });
    renderPage(<AppBuilds title="App builds" />, options());
    expect(await screen.findByText('2 GB')).toBeInTheDocument();
    expect(screen.getByText(/^Removed .* by root@dashapp.cloud$/)).toBeInTheDocument();
    await press(document.body, 'Remove old ones now');
    fill(await dialog(), 'Why', 'room for backups');
    await press(await dialog(), 'Remove');
    expect(await screen.findByText('Old installers are removed.')).toBeInTheDocument();
    expect(api.to(`POST ${T}/installers/tidy`)[0]?.body).toEqual({ keep: 1, reason: 'room for backups' });
    await gone();
    await press(document.body, 'Remove old ones now');
    await press(await dialog(), 'Cancel');
    await gone();

    fill(document.body, 'Versions that keep their files', '0');
    await press(document.body, 'Save');
    expect(await screen.findByText('Keep the installers of 1 to 20 versions.')).toBeInTheDocument();
    fill(document.body, 'Versions that keep their files', '3');
    await userEvent.click(screen.getByRole('switch', { name: 'Remove older ones by themselves' }));
    await press(document.body, 'Save');
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/installers`)[0]?.body).toEqual({ auto: true, keep: 3 });
  });

  it('has nothing to remove while no more than the kept versions have files', async () => {
    const one = { version: '1.3.0', files: 4, bytes: GB, at: DAY, removed: null };
    const api = mockApi({ [`GET ${T}`]: now, [`GET ${T}/installers`]: { configured: true, stray: 0, versions: [one] } });
    const { unmount } = renderPage(<AppBuilds title="App builds" />, options());
    expect(await screen.findByRole('button', { name: 'Remove old ones now' })).toBeDisabled();
    unmount();
    api.set(`GET ${T}/installers`, { configured: true, stray: 2, versions: [one] });
    renderPage(<AppBuilds title="App builds" />, options());
    expect(await screen.findByRole('button', { name: 'Remove old ones now' })).toBeEnabled();
  });

  it('says when no folder is set up, and tries again when the tools are silent', async () => {
    const api = mockApi({ [`GET ${T}`]: { configured: true, reachable: false, why: 'The server tools do not answer.', locked: false }, [`GET ${T}/installers`]: { configured: false, stray: 0, versions: [] } });
    renderPage(<AppBuilds title="App builds" />, options());
    expect(await screen.findByText('The server tools do not answer.')).toBeInTheDocument();
    api.set(`GET ${T}`, now);
    await press(document.body, 'Try again');
    expect(await screen.findByText('No folder of installers is set up on this server.')).toBeInTheDocument();
  });
});

describe('Server activity', () => {
  it('lists every action and every job', async () => {
    const line = { at: DAY, by: 'root@dashapp.cloud', action: 'stop', target: 'rabbitmq', reason: 'a test', outcome: 'refused' as const, detail: 'It can be restarted, not stopped.' };
    mockApi({ [`GET ${T}`]: now, [`GET ${T}/audit`]: { lines: [line, { ...line, action: 'something-new', outcome: 'done', detail: '' }], jobs: [{ ...job, status: 'failed', error: 'No room.' }] } });
    renderPage(<ServerActivity title="Server activity" />, options());
    expect(await screen.findByText('Stopped')).toBeInTheDocument();
    expect(screen.getByText('something-new')).toBeInTheDocument();
    expect(screen.getByText('Refused')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Jobs' })).getByText('No room.')).toBeInTheDocument();
    expect(screen.getByText('App builds: keep from 5 to 1')).toBeInTheDocument();
  });
});

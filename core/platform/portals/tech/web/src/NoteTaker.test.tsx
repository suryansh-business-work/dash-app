import { mockApi, refused, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import type { NoteTaker as Answer } from './api.ts';
import { fill, noteTakerRules, options, pick, press, TECH } from './fixtures.ts';
import { NoteTaker } from './NoteTaker.tsx';

const PATH = `GET ${TECH}/note-taker`;
const SAVE = `PUT ${TECH}/settings/note-taker`;
const answer: Answer = {
  settings: noteTakerRules, heardAt: '2026-12-24T10:00:00Z', fresh: true, paused: '', server: { cpu: 12, memory: 60.5, disk: null },
  portals: [{ id: 'ai', name: 'AI' }, { id: 'bookings', name: 'Bookings' }, { id: 'crm', name: 'CRM' }, { id: 'employee', name: 'Employee' }, { id: 'tech', name: 'Tech' }],
  health: {
    service: { configured: true, reachable: true, active: 2, max: 4 }, now: { recording: 1, 'waiting-admission': 1, queued: 3, scheduled: 5 },
    lastDay: { ready: 6, failed: 3 }, failures: { WORKER_UNAVAILABLE: 1, DENIED_ENTRY: 1, '': 1 }, costUsd: 1.234,
  },
  history: [{ id: 'h', what: 'Note taker: max minutes from 0 to 60', by: 'root@dashapp.cloud', at: '2026-12-24T09:00:00Z' }],
};
const open = (over: Partial<Answer> = {}) => {
  const api = mockApi({ [PATH]: { ...answer, ...over }, [SAVE]: { settings: {} } });
  renderPage(<NoteTaker title="Note taker" />, options());
  return api;
};

it('shows how the note taker is doing', async () => {
  open();
  expect(await screen.findByText('2 of 4 places in use')).toBeInTheDocument();
  expect(screen.getByText('1 waiting to be let in')).toBeInTheDocument();
  expect(screen.getByText('5 booked for later')).toBeInTheDocument();
  expect(screen.getByText('3 failed')).toBeInTheDocument();
  expect(screen.getByText('$1.23')).toBeInTheDocument();
  expect(screen.getByText('60.5%')).toBeInTheDocument();
  const failures = within(screen.getByRole('table', { name: 'Failures' }));
  expect(failures.getByText('The recording service was not there for half an hour')).toBeInTheDocument();
  expect(failures.getByText('denied entry')).toBeInTheDocument();
  expect(failures.getByText('No reason given')).toBeInTheDocument();
  expect(screen.getByText('Note taker: max minutes from 0 to 60')).toBeInTheDocument();
  expect(screen.queryByRole('alert', { name: /not joined/ })).not.toBeInTheDocument();
});

it('says what stands in its way', async () => {
  open({
    paused: 'The server has no room for another meeting now: the disk is 97% full.', fresh: false, server: null, settings: { ...noteTakerRules, off: true },
    health: { ...answer.health!, failures: {}, service: { configured: true, reachable: false, why: 'The meeting capture service did not answer.' } },
  });
  expect(await screen.findByText(/^New meetings are not joined for now\. The server has no room .* 97% full\. The ones it is in go on/)).toBeInTheDocument();
  expect(screen.getByText(/switched off for everybody/)).toBeInTheDocument();
  expect(screen.getByText(/^The AI portal was last heard on/)).toBeInTheDocument();
  expect(screen.getByText('The meeting capture service did not answer.')).toBeInTheDocument();
  expect(screen.getByText('Silent')).toBeInTheDocument();
  expect(screen.queryByText('Memory')).not.toBeInTheDocument();
});

it('waits for the first news and reads again every 15 seconds', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const api = open({ health: null, heardAt: null, fresh: false });
  expect(await screen.findByText(/has not said yet/)).toBeInTheDocument();
  api.set(PATH, { ...answer, health: { ...answer.health!, service: { configured: false, reachable: false, why: 'The meeting capture service is not set up.' } } });
  await vi.advanceTimersByTimeAsync(16_000);
  expect(await screen.findByText('The meeting capture service is not set up.')).toBeInTheDocument();
  vi.useRealTimers();
});

it('can be tried again when it does not answer', async () => {
  const api = mockApi({ [PATH]: refused('Not now.') });
  renderPage(<NoteTaker title="Note taker" />, options());
  expect(await screen.findByText('Not now.')).toBeInTheDocument();
  api.set(PATH, answer);
  await press(document.body, 'Try again');
  expect(await screen.findByText('2 of 4 places in use')).toBeInTheDocument();
});

it('saves the rules for every organization', async () => {
  const api = open({ settings: { ...noteTakerRules, offPortals: ['tech'], names: { crm: 'Sales Notes' } } });
  await screen.findByText('Rules for every organization');
  expect(screen.getByRole('checkbox', { name: 'Tech' })).not.toBeChecked();
  fill(document.body, 'Longest meeting, in minutes', '3');
  fill(document.body, 'Join none when memory is at, in %', '20');
  await press(document.body, 'Save');
  expect(await screen.findByText('Use 0 to leave it to each organization, or a whole number from 5 to 240 minutes.')).toBeInTheDocument();
  expect(screen.getByText('Use a whole number from 50 to 100 percent.')).toBeInTheDocument();
  fill(document.body, 'Longest meeting, in minutes', '60');
  fill(document.body, 'Join none when memory is at, in %', '90');
  fill(document.body, 'Name in meetings of AI', 'Dash Notes');
  await userEvent.click(screen.getByRole('checkbox', { name: 'CRM' }));
  await userEvent.click(screen.getByRole('switch', { name: 'The note taker may join meetings' }));
  await pick(document.body, 'Language people usually speak', 'Hindi');
  await press(document.body, 'Save');
  expect(await screen.findByText('Saved. The AI portal hears it at once.')).toBeInTheDocument();
  expect(api.to(SAVE)[0]?.body).toEqual({
    ...noteTakerRules, off: true, offPortals: ['crm', 'tech'], names: { ai: 'Dash Notes', bookings: '', crm: 'Sales Notes', employee: '', tech: '' }, maxMinutes: 60, memoryLimit: 90, defaultLanguage: 'hi',
  });
});

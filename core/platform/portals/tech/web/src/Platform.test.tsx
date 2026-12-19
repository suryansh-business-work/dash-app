import { formatDate, formatDateTime } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { OwnErrors as Report, PortalMode, Unlock } from './api.ts';
import { instant, localInput } from './common.tsx';
import { fill, gone, options, pick, press, TECH } from './fixtures.ts';
import { OwnErrors } from './OwnErrors.tsx';
import { PortalModes } from './PortalModes.tsx';
import { UnlockCard } from './Unlock.tsx';

const root = options(sessionAs('tech', 'member', 'root@dashapp.cloud', true));
const PAST = '2020-01-01T10:00:00.000Z';
const FUTURE = '2099-01-01T10:00:00.000Z';

describe('Portal modes', () => {
  const MODES = `${TECH}/portal-modes`;
  const live: PortalMode = { portal: 'crm', name: 'CRM', mode: 'live', message: '', now: false };
  const items: PortalMode[] = [
    live,
    { portal: 'hr', name: 'HR', mode: 'maintenance', message: 'Back at noon.', startsAt: PAST, endsAt: FUTURE, by: 'root@dashapp.cloud', at: PAST, now: true },
    { portal: 'ai', name: 'AI', mode: 'coming-soon', message: '', startsAt: FUTURE, endsAt: null, now: false },
    { portal: 'legal', name: 'Legal', mode: 'maintenance', message: '', startsAt: null, endsAt: PAST, now: false },
  ];
  const answer = { items, history: [{ id: 'h1', what: 'HR: maintenance', by: 'root@dashapp.cloud', at: PAST }] };
  const row = (name: string) => within(screen.getByText(name).closest('tr')!);

  it('says where each portal stands', async () => {
    mockApi({ [`GET ${MODES}`]: answer });
    renderPage(<PortalModes title="Portal modes" />, root);
    await screen.findByRole('table', { name: 'Portal modes' });
    expect(row('CRM').getByText('Live')).toBeInTheDocument();
    expect(row('HR').getByText('Planned work')).toBeInTheDocument();
    expect(row('HR').getByText(`From ${formatDateTime(PAST)} to ${formatDateTime(FUTURE)}`)).toBeInTheDocument();
    expect(row('AI').getByText('Planned')).toBeInTheDocument();
    expect(row('AI').getByText(`From ${formatDateTime(FUTURE)}, until it is opened again`)).toBeInTheDocument();
    expect(row('Legal').getByText('Time is up')).toBeInTheDocument();
    expect(screen.getByText('HR: maintenance')).toBeInTheDocument();
  });

  it('closes a portal for some hours, and opens it again', async () => {
    const api = mockApi({ [`GET ${MODES}`]: answer, [`PUT ${MODES}/crm`]: live, [`PUT ${MODES}/hr`]: live });
    renderPage(<PortalModes title="Portal modes" />, root);
    await userEvent.click(await screen.findByRole('button', { name: 'Change CRM' }));
    const dialog = await screen.findByRole('dialog', { name: 'CRM' });
    expect(within(dialog).queryByLabelText('Message')).not.toBeInTheDocument();
    await pick(dialog, 'The portal is', 'Closed for planned work');
    fill(dialog, 'Message', 'A short break.');
    fill(dialog, 'Closes at', '2099-01-01T10:00');
    fill(dialog, 'Opens again at', '2099-01-01T09:00');
    await press(dialog, 'Save');
    expect(await within(dialog).findByText('It ends later than now, and after it starts.')).toBeInTheDocument();
    fill(dialog, 'Closes at', '');
    await press(dialog, 'Save');
    await gone('CRM');
    expect(api.to(`PUT ${MODES}/crm`)[0]?.body).toEqual({ mode: 'maintenance', message: 'A short break.', startsAt: '', endsAt: instant('2099-01-01T09:00') });
    await userEvent.click(screen.getByRole('button', { name: 'Change HR' }));
    const open = await screen.findByRole('dialog', { name: 'HR' });
    expect(within(open).getByLabelText('Closes at')).toHaveValue(localInput(PAST));
    await press(open, 'Cancel');
    await gone('HR');
  });

  it('is for platform admins alone', () => {
    const api = mockApi({});
    renderPage(<PortalModes title="Portal modes" />, options());
    expect(screen.getByText('Only dashapp platform admins close a portal.')).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });
});

describe('Errors of the portals themselves', () => {
  const OWN = `${TECH}/runtime/own`;
  const report: Report = {
    total: 3, days: [{ day: '2026-12-18', count: 1 }, { day: '2026-12-19', count: 2 }],
    portals: [{ name: 'CRM', page: 2, server: 1 }],
    top: [
      { id: 'p1', portal: 'CRM', side: 'page', name: 'TypeError', message: 'x is undefined', page: '/leads', release: '1.2.0', count: 2, last: PAST },
      { id: 'p2', portal: 'CRM', side: 'server', name: 'Error', message: 'No answer', page: '', release: '', count: 1, last: PAST },
    ],
  };

  it('counts them by day, portal and error', async () => {
    const api = mockApi({ [`GET ${OWN}`]: report });
    renderPage(<OwnErrors org="acme" />, root);
    expect(await screen.findByText('TypeError: x is undefined')).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Errors per day' })).toHaveTextContent(`${formatDate('2026-12-18')}: 1 error${formatDate('2026-12-19')}: 2 errors`);
    expect(screen.getByText('CRM, server')).toBeInTheDocument();
    api.set(`GET ${OWN}`, { total: 0, days: [], portals: [], top: [] });
    await pick(document.body, 'Days', 'Last 30 days');
    expect(await screen.findByText('No portal reported an error in these days.')).toBeInTheDocument();
    expect(api.to(`GET ${OWN}`).map((c) => c.query.get('days'))).toEqual(['7', '30']);
  });
});

describe('The code before the keys', () => {
  const LOCK = `${TECH}/secrets/unlock`;
  const off: Unlock = { on: false, openUntil: null, minutes: 15, history: [] };
  const type = async (button: string, title: string) => {
    await press(document.body, button);
    const dialog = await screen.findByRole('dialog', { name: title });
    expect(within(dialog).getByText('A code goes to root@dashapp.cloud. It works for 10 minutes.')).toBeInTheDocument();
    return dialog;
  };

  it('is switched on with a code, opens the keys and is switched off again', async () => {
    const api = mockApi({ [`GET ${LOCK}`]: off, [`POST ${LOCK}/code`]: { ask: 'a1', minutes: 10 }, [`POST ${LOCK}`]: {} });
    renderPage(<UnlockCard org="acme" />, root);
    expect(await screen.findByText(/Off: a platform admin reveals a key/)).toBeInTheDocument();
    const on = await type('Switch on', 'Ask for a code first');
    await press(on, 'Confirm');
    expect(await within(on).findByText('Type the 6 digits from the email.')).toBeInTheDocument();
    fill(on, 'Code', '123456');
    api.set(`GET ${LOCK}`, { ...off, on: true, history: [{ id: 'h1', what: 'Switched on', by: 'root@dashapp.cloud', at: PAST }] });
    await press(on, 'Confirm');
    expect(await screen.findByText(/Locked. A code from an email opens the keys for 15 minutes/)).toBeInTheDocument();
    expect(screen.getByText('Switched on')).toBeInTheDocument();
    await gone();
    const open = await type('Send me a code', 'Unlock the keys');
    fill(open, 'Code', '654321');
    api.set(`GET ${LOCK}`, { ...off, on: true, openUntil: FUTURE });
    await press(open, 'Confirm');
    expect(await screen.findByText(`Open for you until ${formatDateTime(FUTURE)}.`)).toBeInTheDocument();
    await gone();
    await press(await type('Switch off', 'Reveal keys without a code'), 'Cancel');
    await gone();
    expect(api.to(`POST ${LOCK}`).map((c) => c.body)).toEqual([{ ask: 'a1', code: '123456', on: true }, { ask: 'a1', code: '654321' }]);
  });

  it('says why no code was sent', async () => {
    mockApi({ [`GET ${LOCK}`]: off, [`POST ${LOCK}/code`]: { status: 429, body: { error: 'You asked for many codes.' } } });
    renderPage(<UnlockCard org="acme" />, root);
    await userEvent.click(await screen.findByRole('button', { name: 'Switch on' }));
    expect(await screen.findByText('You asked for many codes.')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Switch on' })).toBeEnabled());
  });
});

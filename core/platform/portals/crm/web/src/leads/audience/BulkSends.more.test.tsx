import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, M, member, owner, pick } from '../../fixtures.ts';
import type { BroadcastCheck, BroadcastDetail, Safety } from './api.ts';
import { BulkSends, SafetyPanel } from './BulkSends.tsx';

vi.setConfig({ testTimeout: 30_000 });

const fail = (error: string) => ({ status: 500, body: { error } });
const draft = record({ name: 'Spring menu', channel: 'whatsapp', status: 'draft', message: 'Hi' }, { id: 'b1' });
const detail = (state: string, actions: string[], over: Partial<BroadcastDetail> = {}): BroadcastDetail => ({
  broadcast: { ...draft, values: { ...draft.values, status: state } }, state, actions, daysLeft: 0, perDay: 0, allPaused: false,
  counters: { total: 1, sent: 0, pending: 1, paused: 0, sending: 0, failed: 0, skipped: 0, cancelled: 0, delivered: 0, replied: 0, optedOut: 0 },
  ...over,
});
const lists = [{ id: 'l1', name: 'Hot', description: '', kind: 'manual' as const, filter: null, count: 2, sendable: 2 }];

/** Closes the toast saying `text`, so the next one in the queue shows. */
async function dismiss(text: string) {
  const toast = (await screen.findByText(text)).closest('[role="alert"],[role="status"]') as HTMLElement;
  await userEvent.click(within(toast).getByRole('button', { name: 'Close', hidden: true }));
  await waitFor(() => expect(screen.queryByText(text)).not.toBeInTheDocument());
}

async function openSend() {
  await userEvent.click(await screen.findByRole('button', { name: 'Spring menu' }));
  return screen.findByRole('dialog', { name: 'Bulk send' });
}

describe('Bulk sends list', () => {
  it('shows unknown states and channels, the start time, and empty counts', async () => {
    mockApi({
      [`GET ${M}/broadcasts`]: { items: [{ ...draft, values: { ...draft.values, status: 'archived', channel: 'fax', startedAt: '2026-12-01T10:00:00Z' } }], total: 1 },
    });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    const table = await screen.findByRole('table', { name: 'Bulk sends' });
    expect(within(table).getByText('archived')).toBeInTheDocument();
    expect(within(table).getByText('fax')).toBeInTheDocument();
    expect(within(table).getByText(/^Started /)).toBeInTheDocument();
    expect(within(table).getAllByText('—')).toHaveLength(2);
  });

  it('sends a file with a WhatsApp message', async () => {
    const file = { id: 'f1', name: 'menu.pdf', mime: 'application/pdf', size: 1 };
    class Upload {
      status = 201;
      responseText = JSON.stringify(file);
      upload = {};
      onload: (() => void) | null = null;
      open() {}
      setRequestHeader() {}
      abort() {}
      send() { setTimeout(() => this.onload?.(), 0); }
    }
    vi.stubGlobal('XMLHttpRequest', Upload);
    const api = mockApi({ [`GET ${M}/broadcasts`]: { items: [], total: 0 }, [`POST ${M}/broadcasts`]: draft });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'New bulk send' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'Menu' } });
    fireEvent.change(within(dialog).getByLabelText('Message'), { target: { value: 'Our menu' } });
    fireEvent.change(dialog.querySelector<HTMLInputElement>('input[type=file]')!, { target: { files: [new File(['x'], 'menu.pdf', { type: 'application/pdf' })] } });
    expect(await within(dialog).findByText('menu.pdf')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save draft' }));
    await waitFor(() => expect(api.to(`POST ${M}/broadcasts`)[0]?.body).toMatchObject({ values: { channel: 'whatsapp', file } }));
  });

  it('shows a failed list', async () => {
    mockApi({ [`GET ${M}/broadcasts`]: fail('Sends are down') });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    expect(await screen.findByText('Sends are down')).toBeInTheDocument();
  });

  it('creates an email send with a subject from a list and type, and cancels a second one', async () => {
    const api = mockApi({
      [`GET ${M}/broadcasts`]: { items: [], total: 0 },
      [`POST ${CRM}/broadcasts-write`]: { subject: 'Tasting', message: 'Hi there', warnings: [] },
      [`POST ${M}/broadcasts`]: draft,
    });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'New bulk send' }));
    let dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'Mail out' } });
    await pick('Channel', 'Email', dialog);
    await pick('Saved list', 'Hot (2)', dialog);
    await pick('Lead type', 'Partner', dialog);
    fireEvent.change(within(dialog).getByLabelText('Message'), { target: { value: 'Hello' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save draft' }));
    expect(await within(dialog).findByText('Add a subject for an email send.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Writing help and attachment' }));
    fireEvent.change(within(dialog).getByLabelText('What is it for?'), { target: { value: 'Invite' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Write with AI' }));
    await waitFor(() => expect(within(dialog).getByLabelText('Subject')).toHaveValue('Tasting'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save draft' }));
    await waitFor(() => expect(api.to(`POST ${M}/broadcasts`)).toHaveLength(1));
    expect(api.to(`POST ${M}/broadcasts`)[0]!.body).toEqual({ values: { name: 'Mail out', channel: 'email', subject: 'Tasting', message: 'Hi there', audienceList: 'l1', audienceType: 'partner', status: 'draft' } });
    expect(await screen.findByText('Draft saved.')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'New bulk send' }));
    dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('keeps the subject when the AI writes none, and says when writing fails', async () => {
    let n = 0;
    mockApi({
      [`GET ${M}/broadcasts`]: { items: [], total: 0 },
      [`POST ${CRM}/broadcasts-write`]: () => { n += 1; return n === 1 ? fail('The AI is busy') : { subject: '', message: 'Hey', warnings: [] }; },
    });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'New bulk send' }));
    const dialog = await screen.findByRole('dialog');
    await pick('Channel', 'Email', dialog);
    fireEvent.change(within(dialog).getByLabelText('Subject'), { target: { value: 'Mine' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Writing help and attachment' }));
    fireEvent.change(within(dialog).getByLabelText('What is it for?'), { target: { value: 'Invite' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Write with AI' }));
    expect(await screen.findByText('The AI is busy')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Write with AI' }));
    await waitFor(() => expect(within(dialog).getByLabelText('Message')).toHaveValue('Hey'));
    expect(within(dialog).getByLabelText('Subject')).toHaveValue('Mine');
  });
});

const check: BroadcastCheck = {
  matched: 5, eligible: 0, skipped: { 'odd-reason': 2 }, strangers: 0, perDay: 0, days: 0, warnings: ['NEW_ONE' as 'HAS_LINK'], problem: 'The message is empty.', maxRecipients: 10,
  samples: [{ lead: 'a', name: 'Blue', recipient: 'a@x.com', subject: 'Hello Blue', body: 'Body' }],
};

describe('Bulk send detail', () => {
  it('shows a draft check with a problem, unknown reasons and a sample subject; start stays off', async () => {
    mockApi({
      [`GET ${M}/broadcasts`]: { items: [draft], total: 1 },
      [`GET ${CRM}/broadcasts/b1/detail`]: detail('draft', ['start']),
      [`POST ${CRM}/broadcasts/b1/check`]: check,
    });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    const drawer = await openSend();
    expect(await within(drawer).findByText('0 of 5 matching leads get this message.')).toBeInTheDocument();
    expect(within(drawer).getByText('Left out — odd-reason: 2')).toBeInTheDocument();
    expect(within(drawer).getByText('NEW_ONE')).toBeInTheDocument();
    expect(within(drawer).getByText('The message is empty.')).toBeInTheDocument();
    expect(within(drawer).getByText('Hello Blue')).toBeInTheDocument();
    expect(within(drawer).getByText('No daily cap.')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('checkbox', { name: /These people agreed/ }));
    expect(within(drawer).getByRole('button', { name: 'Start' })).toBeDisabled();
  });

  it('says when the check fails and when an action fails', async () => {
    mockApi({
      [`GET ${M}/broadcasts`]: { items: [draft], total: 1 },
      [`GET ${CRM}/broadcasts/b1/detail`]: detail('draft', ['cancel']),
      [`POST ${CRM}/broadcasts/b1/check`]: fail('Cannot check now'),
      [`POST ${CRM}/broadcasts/b1/status`]: fail('Cannot cancel now'),
    });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    const drawer = await openSend();
    await dismiss('Cannot check now');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByText('Cannot cancel now')).toBeInTheDocument();
  });

  it('shows a paused send with its reason, pause-all, an unknown state and action, and closes', async () => {
    const api = mockApi({
      [`GET ${M}/broadcasts`]: { items: [draft], total: 1 },
      [`GET ${CRM}/broadcasts/b1/detail`]: detail('paused', ['resume'], {
        broadcast: { ...draft, values: { ...draft.values, status: 'paused', pausedReason: 'Too many opt-outs.', file: { id: 'f1', name: 'menu.pdf', mime: 'application/pdf', size: 1 } } }, allPaused: true,
      }),
      [`GET ${CRM}/broadcasts/b1/recipients`]: { items: [], total: 0, page: 1, pageSize: 25 },
      [`POST ${CRM}/broadcasts/b1/status`]: { broadcast: draft, result: {} },
    });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    const drawer = await openSend();
    expect(await within(drawer).findByText('Too many opt-outs.')).toBeInTheDocument();
    expect(within(drawer).getByText(/Pause all is on/)).toBeInTheDocument();
    expect(await within(drawer).findByText('No recipients here.')).toBeInTheDocument();
    api.set(`GET ${CRM}/broadcasts/b1/detail`, detail('archived', ['archive']));
    await userEvent.click(within(drawer).getByRole('button', { name: 'Resume' }));
    await dismiss('Resumed.');
    expect(await within(drawer).findByText('archived')).toBeInTheDocument();
    // An action this page has no label for still runs and says "Done.".
    const unnamed = within(drawer).getAllByRole('button').find((b) => b.textContent === '')!;
    await userEvent.click(unnamed);
    await dismiss('Done.');
    expect(api.to(`POST ${CRM}/broadcasts/b1/status`).map((c) => c.body)).toEqual([{ action: 'resume', agree: false }, { action: 'archive', agree: false }]);
    fireEvent.click(document.querySelector('.MuiBackdrop-root')!);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Bulk send' })).not.toBeInTheDocument());
  });

  it('shows a failed detail load', async () => {
    mockApi({ [`GET ${M}/broadcasts`]: { items: [draft], total: 1 }, [`GET ${CRM}/broadcasts/b1/detail`]: fail('Detail is down') });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    const drawer = await openSend();
    expect(await within(drawer).findByText('Detail is down')).toBeInTheDocument();
  });

  it('filters and pages recipients, records replies, clears an outcome and shows errors', async () => {
    const items = [
      { lead: 'a', recipient: null, status: 'failed', error: 'Bad number', doneAt: null, outcome: 'replied' as const },
      { lead: 'b', recipient: 'b@x.com', status: 'sent', error: null, doneAt: null, outcome: 'opted-out' as const },
    ];
    let outcomes = 0;
    const api = mockApi({
      [`GET ${M}/broadcasts`]: { items: [draft], total: 1 },
      [`GET ${CRM}/broadcasts/b1/detail`]: detail('running', ['pause']),
      [`GET ${CRM}/broadcasts/b1/recipients`]: { items, total: 40, page: 1, pageSize: 25 },
      [`POST ${CRM}/broadcasts/b1/recipients/a/outcome`]: () => { outcomes += 1; return outcomes === 3 ? fail('Cannot record') : { replied: 1, optedOut: 0 }; },
    });
    renderPage(<BulkSends lists={lists} />, { session: member, definition });
    const drawer = await openSend();
    const table = await within(drawer).findByRole('table', { name: 'Recipients' });
    const first = within(table).getAllByRole('row')[1]!;
    expect(within(first).getByText('a')).toBeInTheDocument();
    expect(within(first).getByText('Bad number')).toBeInTheDocument();
    expect(within(first).getByText('Replied', { selector: 'td' })).toBeInTheDocument();
    expect(within(table).getByText('Asked to stop')).toBeInTheDocument();
    await userEvent.click(within(first).getByRole('button', { name: 'Replied' }));
    await userEvent.click(within(first).getByRole('button', { name: 'Clear' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/broadcasts/b1/recipients/a/outcome`).map((c) => c.body)).toEqual([{ outcome: 'replied' }, { outcome: 'clear' }]));
    await userEvent.click(within(first).getByRole('button', { name: 'Opted out' }));
    expect(await screen.findByText('Cannot record')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(api.to(`GET ${CRM}/broadcasts/b1/recipients`).at(-1)?.query.get('page')).toBe('2'));
    await pick('Recipient status', 'failed', drawer);
    await waitFor(() => expect(api.to(`GET ${CRM}/broadcasts/b1/recipients`).at(-1)?.query.get('status')).toBe('failed'));
    expect(api.to(`GET ${CRM}/broadcasts/b1/recipients`).at(-1)?.query.get('page')).toBe('1');
    api.set(`GET ${CRM}/broadcasts/b1/recipients`, fail('Recipients are down'));
    await pick('Recipient status', 'sent', drawer);
    expect(await within(drawer).findByText('Recipients are down')).toBeInTheDocument();
  });
});

const safety: Safety = {
  policy: { dailyCap: 60, hourlyCap: 0, minGapSeconds: 45, maxGapSeconds: 120, quietStart: '21:00', quietEnd: '09:00', utcOffsetMinutes: 330, paused: true, version: 2 },
  autoPause: true, highOptOut: 0.05, minSentForRate: 20,
  status: { sentToday: 5, sentThisHour: 1, failedToday: 0, pending: 10, nextSendAt: '2026-12-14T10:00:00Z', quietNow: false },
};

describe('Safety, more', () => {
  it('checks quiet hours, saves the hourly cap and auto-pause, and shows failures', async () => {
    let puts = 0;
    const api = mockApi({
      [`GET ${CRM}/broadcast-safety`]: safety,
      [`PUT ${CRM}/broadcast-safety`]: () => { puts += 1; return puts === 1 ? fail('Cannot save') : safety; },
      [`POST ${CRM}/broadcast-safety/pause-all`]: fail('Cannot pause'),
    });
    renderPage(<SafetyPanel />, { session: owner, definition });
    expect(await screen.findByText(/^Next message at /)).toBeInTheDocument();
    expect(screen.queryByText(/Quiet hours now/)).not.toBeInTheDocument();
    // The loaded policy reaches the fields a moment after the page shows it, and would undo what is typed before.
    await waitFor(() => expect(screen.getByLabelText('Quiet from')).toHaveValue(safety.policy.quietStart));
    fireEvent.change(screen.getByLabelText('Quiet from'), { target: { value: '9pm' } });
    fireEvent.change(screen.getByLabelText('Quiet until'), { target: { value: 'nine' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use HH:mm, such as 21:00.')).toBeInTheDocument();
    expect(screen.getByText('Use HH:mm, such as 09:00.')).toBeInTheDocument();
    expect(api.to(`PUT ${CRM}/broadcast-safety`)).toHaveLength(0);
    fireEvent.change(screen.getByLabelText('Quiet from'), { target: { value: '22:00' } });
    fireEvent.change(screen.getByLabelText('Quiet until'), { target: { value: '08:00' } });
    fireEvent.change(screen.getByLabelText('Most an hour'), { target: { value: 'x' } });
    await userEvent.click(screen.getByRole('switch', { name: /Pause a send by itself/ }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Cannot save')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/broadcast-safety`)).toHaveLength(2));
    expect(api.to(`PUT ${CRM}/broadcast-safety`)[1]!.body).toMatchObject({ quietStart: '22:00', quietEnd: '08:00', hourlyCap: 0, autoPause: false });
    await dismiss('Safety settings saved.');
    await userEvent.click(screen.getByRole('switch', { name: 'Pause all bulk sends' }));
    expect(await screen.findByText('Cannot pause')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/broadcast-safety/pause-all`)[0]!.body).toEqual({ on: false });
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${CRM}/broadcast-safety`]: fail('Safety is down') });
    renderPage(<SafetyPanel />, { session: owner, definition });
    expect(await screen.findByText('Safety is down')).toBeInTheDocument();
  });
});

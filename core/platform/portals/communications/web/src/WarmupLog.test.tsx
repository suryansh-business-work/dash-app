import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition } from './fixtures.ts';
import { didWith, WarmupLog } from './WarmupLog.tsx';
import { W } from './warmupFixtures.ts';
import type { LogRow } from './warmupApi.ts';

const PATH = `GET ${W}/logs`;
const boss = sessionAs('communications', 'admin', 'boss@acme.com');
const row = (id: string, more: Partial<LogRow> = {}): LogRow => ({
  id, kind: 'send', fromEmail: 'a@acme.com', toEmail: 'b@acme.com', subject: `Subject ${id}`, status: 'sent', error: '', placement: 'inbox', opened: false, rescued: false, important: false,
  replied: false, sentAt: '2026-12-22T10:00:00Z', checkedAt: null, ...more,
});
const page = (items: LogRow[], total = items.length) => ({ items, total, page: 1, pageSize: 25 });
const open = (answer: unknown = page([])) => {
  const api = mockApi({ [PATH]: answer });
  renderPage(<WarmupLog />, { definition, session: boss });
  return api;
};
const last = (api: ReturnType<typeof mockApi>) => api.to(PATH).at(-1)!.query;

describe('warm-up log', () => {
  it('lists what was sent, where it landed and what the receiver did', async () => {
    open(page([
      row('1', { placement: 'spam', opened: true, rescued: true, important: true, replied: true }),
      row('2', { kind: 'reply', placement: 'promotions' }),
      row('3', { status: 'failed', error: 'Gmail refused it.', placement: 'pending' }),
      row('4', { status: 'skipped', error: 'No mailbox to send to.', placement: 'pending' }),
      row('5', { placement: 'not-found' }),
      row('6', { placement: 'other-tab' }),
      row('7', { placement: 'pending' }),
    ]));
    expect(await screen.findByText('Subject 1')).toBeInTheDocument();
    expect(screen.getByText('opened · moved out of spam · marked important · answered')).toBeInTheDocument();
    expect(screen.getByText('Spam')).toBeInTheDocument();
    expect(screen.getByText('Promotions')).toBeInTheDocument();
    expect(screen.getByText('Answer')).toBeInTheDocument();
    expect(screen.getAllByText('New mail').length).toBeGreaterThan(0);
    expect(screen.getByText('Failed')).toBeInTheDocument();
    expect(screen.getByText('Skipped')).toBeInTheDocument();
    expect(screen.getByText('Gmail refused it.')).toBeInTheDocument();
    expect(screen.getByText('Never arrived')).toBeInTheDocument();
    expect(screen.getByText('Another tab')).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
  });

  it('says so when nothing was sent yet', async () => {
    open();
    expect(await screen.findByText('Nothing was sent yet. The log fills once a mailbox is switched on.')).toBeInTheDocument();
  });

  it('describes what a receiver did', () => {
    expect(didWith(row('x'))).toBe('—');
    expect(didWith(row('x', { opened: true }))).toBe('opened');
  });

  it('asks the server for one kind, status and place, and for a search', async () => {
    const api = open(page([row('1')]));
    await screen.findByText('Subject 1');
    for (const [label, choice, param, value] of [['Kind', 'Answers', 'kind', 'reply'], ['Status', 'Failed', 'status', 'failed'], ['Where it landed', 'Spam', 'placement', 'spam']] as const) {
      await userEvent.click(screen.getByRole('combobox', { name: label }));
      await userEvent.click(await screen.findByRole('option', { name: choice }));
      await waitFor(() => expect(last(api).get(param)).toBe(value));
    }
    expect(last(api).get('kind')).toBe('reply');
    await userEvent.click(screen.getByRole('combobox', { name: 'Kind' }));
    await userEvent.click(await screen.findByRole('option', { name: 'All' }));
    await waitFor(() => expect(last(api).get('kind')).toBe(''));
    await userEvent.type(screen.getByPlaceholderText('Address, subject or problem'), 'hello');
    await waitFor(() => expect(last(api).get('search')).toBe('hello'));
  });

  it('sorts by a column and asks for pages', async () => {
    const api = open(page([row('1')], 60));
    await screen.findByText('Subject 1');
    expect(last(api).get('sort')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'From' }));
    await waitFor(() => expect(last(api).get('sort')).toBe('fromEmail'));
    expect(last(api).get('dir')).toBe('asc');
    expect(last(api).get('pageSize')).toBe('25');
    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(last(api).get('page')).toBe('2'));
  });

  it('says when it does not load', async () => {
    open({ status: 403, body: { error: 'Only owners and admins can do this.' } });
    expect(await screen.findByText('Only owners and admins can do this.')).toBeInTheDocument();
  });
});

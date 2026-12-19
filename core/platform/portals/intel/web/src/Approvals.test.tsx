import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { AuditLine, Suggestion } from './api.ts';
import { Audit } from './Audit.tsx';
import { API, AT, definition, toasts } from './fixtures.ts';
import { Suggestions } from './Suggestions.tsx';

const down = (error: string) => ({ status: 500, body: { error } });

describe('Suggestions', () => {
  const one = (id: string, more: Partial<Suggestion> = {}): Suggestion => ({
    id, note: '', title: `Note ${id}`, body: `Text of ${id}`, folder: 'Policies', tags: ['money'], visibility: 'everyone', was: '', why: 'Guests ask', by: 'sam@acme.com',
    at: AT, expiresAt: AT, status: 'waiting', decidedBy: '', decidedAt: null, reason: '', mayDecide: true, mayWithdraw: false, ...more,
  });
  const list = (items: Suggestion[], waiting = 0) => ({ items, waiting, manager: true });
  const show = (path = '/o/acme/suggestions') => renderPage(<Suggestions title="Suggestions" />, { definition, session: sessionAs('intel'), path });

  it('approves and declines', async () => {
    const calls = mockApi({ [`GET ${API}/suggestions`]: list([one('s1'), one('s2', { was: 'Old words' })], 2), [`POST ${API}/suggestions/s1/decide`]: { status: 409, body: { error: 'The note was changed.' } }, [`POST ${API}/suggestions/s2/decide`]: {} });
    const said = toasts();
    show();
    expect(await screen.findByText('2 suggestions wait.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Note s1' }));
    let drawer = within(await screen.findByRole('dialog'));
    expect(drawer.getByText('A new note')).toBeInTheDocument();
    await userEvent.click(drawer.getByRole('button', { name: 'Approve' }));
    await waitFor(() => expect(said).toContain('The note was changed.'));
    calls.set(`POST ${API}/suggestions/s1/decide`, {});
    await userEvent.click(drawer.getByRole('button', { name: 'Approve' }));
    await waitFor(() => expect(said).toContain('Approved. The note is in the library.'));
    expect(calls.to(`POST ${API}/suggestions/s1/decide`).at(-1)?.body).toEqual({ approve: true, reason: '' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Note s2' }));
    drawer = within(await screen.findByRole('dialog'));
    expect(drawer.getByText('Old words')).toBeInTheDocument();
    fireEvent.change(drawer.getByRole('textbox', { name: 'A word to them' }), { target: { value: 'Not yet' } });
    await userEvent.click(drawer.getByRole('button', { name: 'Decline' }));
    await waitFor(() => expect(said).toContain('Declined.'));
    expect(calls.to(`POST ${API}/suggestions/s2/decide`)[0]?.body).toEqual({ approve: false, reason: 'Not yet' });
  }, 20_000);

  it('shows what was decided and takes one back', async () => {
    const decided = one('s1', { status: 'declined', decidedBy: 'amy@acme.com', decidedAt: AT, reason: 'We have it', mayDecide: false });
    const calls = mockApi({ [`GET ${API}/suggestions`]: list([decided, one('s2', { mayDecide: false, mayWithdraw: true })], 1), [`POST ${API}/suggestions/s2/withdraw`]: {} });
    const said = toasts();
    show('/o/acme/suggestions?suggestion=s1');
    const drawer = await screen.findByRole('dialog');
    expect(drawer).toHaveTextContent('We have it');
    expect(within(drawer).queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByText('1 suggestion waits.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Note s2' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Withdraw' }));
    await waitFor(() => expect(said).toContain('Suggestion withdrawn.'));
    expect(calls.to(`POST ${API}/suggestions/s2/withdraw`)).toHaveLength(1);
  }, 20_000);

  it('says when there is nothing and when it does not load', async () => {
    const calls = mockApi({ [`GET ${API}/suggestions`]: down('Suggestions are down.') });
    show();
    expect(await screen.findByText('Suggestions are down.')).toBeInTheDocument();
    calls.set(`GET ${API}/suggestions`, list([]));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText(/No suggestions yet/)).toBeInTheDocument();
    expect(screen.getByText('Nothing waits.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'State' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Nobody decided in time' }));
    expect(await screen.findByText('No suggestion fits.')).toBeInTheDocument();
    expect(calls.to(`GET ${API}/suggestions`).at(-1)?.query.get('status')).toBe('expired');
  });
});

describe('Audit', () => {
  const line = (seq: number, action: string, detail: string): AuditLine => ({ seq, at: AT, by: 'amy@acme.com', action, detail });
  const show = (role: 'admin' | 'member' = 'admin') => renderPage(<Audit title="Audit" />, { definition, session: sessionAs('intel', role) });

  it('lists who did what, filters it and turns pages', async () => {
    const calls = mockApi({ [`GET ${API}/audit`]: { total: 60, page: 0, pageSize: 50, items: [line(2, 'settings', 'assistantName'), line(1, 'something-new', '')] } });
    show();
    const table = await screen.findByRole('table', { name: 'Audit' });
    expect(table).toHaveTextContent('Changed the settings');
    expect(table).toHaveTextContent('something-new');
    const asked = () => Object.fromEntries(calls.to(`GET ${API}/audit`).at(-1)!.query);
    await userEvent.click(screen.getByRole('button', { name: /next page/i }));
    await waitFor(() => expect(asked()).toEqual({ page: '1' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'What' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Switched a source off' }));
    await waitFor(() => expect(asked()).toEqual({ action: 'source-off' }));
    calls.set(`GET ${API}/audit`, { total: 0, page: 0, pageSize: 50, items: [] });
    fireEvent.change(screen.getByRole('searchbox', { name: 'Person or words' }), { target: { value: 'amy' } });
    expect(await screen.findByText('No line fits.')).toBeInTheDocument();
    expect(asked()).toEqual({ q: 'amy', action: 'source-off' });
  }, 20_000);

  it('checks that no line was touched', async () => {
    const calls = mockApi({ [`GET ${API}/audit`]: { total: 0, page: 0, pageSize: 50, items: [] }, [`GET ${API}/audit/check`]: { ok: true, lines: 1, brokenAt: null } });
    show();
    expect(await screen.findByText('Nothing yet.')).toBeInTheDocument();
    const check = screen.getByRole('button', { name: 'Check every line' });
    await userEvent.click(check);
    expect(await screen.findByText('1 line is as written, and none is missing.')).toBeInTheDocument();
    calls.set(`GET ${API}/audit/check`, { ok: false, lines: 3, brokenAt: 4 });
    await userEvent.click(check);
    const broken = await screen.findByText(/^Line 4 was changed or taken out/);
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(broken).not.toBeInTheDocument();
  });

  it('is for owners and admins, and says when it does not load', async () => {
    const calls = mockApi({ [`GET ${API}/audit`]: down('The audit is down.') });
    const view = show('member');
    expect(screen.getByText(/Only owners and admins/)).toBeInTheDocument();
    expect(calls.calls).toHaveLength(0);
    view.unmount();
    show();
    expect(await screen.findByText('The audit is down.')).toBeInTheDocument();
  });
});

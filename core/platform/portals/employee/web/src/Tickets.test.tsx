import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { TicketMessage, TicketPage } from './desk.ts';
import { definition, ME, member } from './fixtures.ts';
import { Tickets } from './Tickets.tsx';

const T = `${ME}/tickets`;
const ticket = (over: Record<string, unknown> = {}, id = 't1') => record({
  number: 'TKT-00001', subject: 'No VPN', category: 'it', priority: 'high', status: 'open', employee: 'asha@acme.com', employeeName: 'Asha Rao', description: 'It stopped\ntoday', ...over,
}, { id });
const file = (name: string) => ({ id: `f-${name}`, name, mime: 'text/plain', size: 3 });
/** Answers an upload at once. */
class Upload {
  upload = {};
  status = 201;
  responseText = JSON.stringify(file('log.txt'));
  onload: () => void = () => undefined;
  open = vi.fn();
  setRequestHeader = vi.fn();
  send() { queueMicrotask(() => this.onload()); }
}
const said = (kind: TicketMessage['kind'], text: string, over: Partial<TicketMessage> = {}): TicketMessage => ({ id: `${kind}-${text}`, kind, name: 'Tom', text, files: [], at: '2026-12-01T10:00:00.000Z', mine: false, ...over });
const opened = (over: Partial<TicketPage> = {}): TicketPage => ({ ticket: ticket(), files: [], messages: [], handles: false, asks: true, ...over });
const page = (at = '/o/acme/tickets') => renderPage(<Tickets title="Help desk" />, { definition, session: member, path: at });
const inDialog = async (name: RegExp | string) => within(await screen.findByRole('dialog', { name }));

describe('Help desk', () => {
  it('asks for help and opens the new ticket', async () => {
    const api = mockApi({
      [`GET ${T}`]: { mine: [], handled: [], desk: false }, [`POST ${T}`]: { status: 201, body: { ticket: ticket() } }, [`GET ${T}/t1`]: opened(),
    });
    vi.stubGlobal('XMLHttpRequest', Upload);
    page();
    expect(await screen.findByText('You have not asked for help yet.')).toBeInTheDocument();
    expect(screen.queryByRole('tab')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask for help' }));
    const d = await inDialog('Ask for help');
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    for (const text of ['Say what it is about.', 'Choose who can help.', 'Say what happened.']) expect(await d.findByText(text)).toBeInTheDocument();
    await userEvent.type(d.getByLabelText(/What it is about/), 'No VPN');
    await userEvent.click(d.getByRole('combobox', { name: /^For/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'IT' }));
    await userEvent.type(d.getByLabelText(/What happened/), 'It stopped');
    fireEvent.change(d.getByLabelText('Upload Files'), { target: { files: [new File(['abc'], 'log.txt', { type: 'text/plain' })] } });
    expect(await d.findByText('log.txt')).toBeInTheDocument();
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    expect(await screen.findByRole('dialog', { name: 'No VPN' })).toBeInTheDocument();
    expect(api.to(`POST ${T}`)[0]!.body).toEqual({ subject: 'No VPN', category: 'it', priority: 'medium', description: 'It stopped', files: [file('log.txt')] });
    expect(api.to(`GET ${T}`)).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Ask for help' }));
    await userEvent.click((await inDialog('Ask for help')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('follows the conversation, answers, escalates and closes', async () => {
    const api = mockApi({
      [`GET ${T}`]: { mine: [ticket()], handled: [], desk: false },
      [`GET ${T}/t1`]: opened({ files: [file('first.txt')], messages: [said('reply', 'Try again', { files: [file('how.txt')] }), said('reply', 'Still broken', { mine: true })] }),
      [`POST ${T}/t1/replies`]: {}, [`POST ${T}/t1/escalate`]: {}, [`POST ${T}/t1/status`]: { status: 409, body: { error: 'It is closed already.' } },
    });
    page();
    await userEvent.click(await screen.findByText('No VPN'));
    const d = await inDialog('No VPN');
    expect(await d.findByText('Try again')).toBeInTheDocument();
    expect(d.getByRole('link', { name: 'first.txt' })).toHaveAttribute('href', `${T}/t1/files/f-first.txt`);
    expect(d.getByRole('link', { name: 'how.txt' })).toHaveAttribute('href', `${T}/t1/files/f-how.txt`);
    expect(d.getByText('The help desk')).toBeInTheDocument();
    for (const name of ['Resolved', 'Give to a colleague']) expect(d.queryByRole('button', { name })).not.toBeInTheDocument();
    expect(d.queryByRole('checkbox')).not.toBeInTheDocument();

    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    expect(await d.findByText('Write something.')).toBeInTheDocument();
    await userEvent.type(d.getByLabelText('Your answer'), 'It works now');
    await userEvent.click(d.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(d.getByLabelText('Your answer')).toHaveValue(''));
    expect(api.to(`POST ${T}/t1/replies`)[0]!.body).toEqual({ text: 'It works now', files: [], internal: false });

    await userEvent.click(d.getByRole('button', { name: 'Escalate' }));
    const why = await inDialog('It cannot wait');
    await userEvent.click(why.getByRole('button', { name: 'Escalate' }));
    expect(await why.findByText('Say why it cannot wait.')).toBeInTheDocument();
    await userEvent.type(why.getByLabelText(/Why/), 'I cannot work');
    api.set(`GET ${T}/t1`, opened({ ticket: ticket({ escalated: true }), messages: [said('escalation', 'I cannot work', { mine: true })] }));
    await userEvent.click(why.getByRole('button', { name: 'Escalate' }));
    expect(await d.findByText('This cannot wait. The whole help desk was told.')).toBeInTheDocument();
    expect(api.to(`POST ${T}/t1/escalate`)[0]!.body).toEqual({ reason: 'I cannot work' });
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'It cannot wait' })).not.toBeInTheDocument());
    expect(d.getByText('Escalated')).toBeInTheDocument();
    expect(d.queryByRole('button', { name: 'Escalate' })).not.toBeInTheDocument();

    await userEvent.click(d.getByRole('button', { name: 'Close ticket' }));
    expect(await screen.findByText('It is closed already.')).toBeInTheDocument();
    api.set(`POST ${T}/t1/status`, {});
    api.set(`GET ${T}/t1`, opened({ ticket: ticket({ status: 'closed' }), messages: [said('status', 'closed')] }));
    await userEvent.click(d.getByRole('button', { name: 'Close ticket' }));
    expect(await d.findByText(/^Now closed · Tom, /)).toBeInTheDocument();
    expect(d.getByText('This ticket is closed. Open it again to write more.')).toBeInTheDocument();
    await userEvent.click(d.getByRole('button', { name: 'Open again' }));
    await waitFor(() => expect(api.to(`POST ${T}/t1/status`).map((c) => c.body)).toEqual([{ status: 'closed' }, { status: 'closed' }, { status: 'open' }]));
  });

  it('lets the desk write a note, give it away and resolve it', async () => {
    const mine = ticket({ employeeName: 'Ravi', escalated: true, assigneeName: 'Tom' });
    const api = mockApi({
      [`GET ${T}`]: { mine: [], handled: [mine, ticket({ subject: 'A chair', status: 'resolved', priority: 'low' }, 't2')], desk: true },
      [`GET ${T}/t1`]: opened({ ticket: ticket({ assignee: 'tom@acme.com' }), handles: true, messages: [said('note', 'Ask the vendor'), said('handler', 'Tom'), said('handler', '')] }),
      [`GET ${ME}/directory`]: { departments: [], teams: [], items: [{ name: 'Meera Iyer', email: 'meera@acme.com', jobTitle: 'IT lead' }, { name: null, email: 'tom@acme.com', jobTitle: null }] },
      [`POST ${T}/t1/replies`]: {}, [`POST ${T}/t1/handler`]: {}, [`POST ${T}/t1/status`]: {},
    });
    page('/o/acme/tickets?selectedtab=answer');
    expect(await screen.findByRole('tab', { name: /To answer/ })).toHaveTextContent('1');
    expect(screen.getByText('Ravi')).toBeInTheDocument();
    expect(screen.getByText('Escalated')).toBeInTheDocument();
    expect(screen.getByText('Low')).toBeInTheDocument();
    await userEvent.click(screen.getByText('No VPN'));
    const d = await inDialog('No VPN');
    expect(await d.findByText('Only for the help desk')).toBeInTheDocument();
    expect(d.getByText(/^Given to Tom · /)).toBeInTheDocument();
    expect(d.getByText(/^Given back to the help desk · /)).toBeInTheDocument();

    await userEvent.click(d.getByRole('checkbox', { name: 'A note that only the help desk sees' }));
    expect(d.queryByText('Files')).not.toBeInTheDocument();
    await userEvent.type(d.getByLabelText('Note'), 'Wait');
    await userEvent.click(d.getByRole('button', { name: 'Add note' }));
    await waitFor(() => expect(api.to(`POST ${T}/t1/replies`)[0]?.body).toEqual({ text: 'Wait', files: [], internal: true }));

    await userEvent.click(d.getByRole('button', { name: 'Give to a colleague' }));
    const give = await inDialog('Who handles it');
    await userEvent.click(give.getByLabelText('Colleague'));
    await userEvent.click(await screen.findByRole('option', { name: 'Meera Iyer, IT lead' }));
    await userEvent.click(give.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${T}/t1/handler`)[0]?.body).toEqual({ assignee: 'meera@acme.com' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Who handles it' })).not.toBeInTheDocument());
    await userEvent.click(d.getByRole('button', { name: 'Escalate' }));
    await userEvent.click((await inDialog('It cannot wait')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'It cannot wait' })).not.toBeInTheDocument());

    await userEvent.click(d.getByRole('button', { name: 'Resolved' }));
    await waitFor(() => expect(api.to(`POST ${T}/t1/status`)[0]?.body).toEqual({ status: 'resolved' }));
  });

  it('opens a ticket from a notice, also one that is gone', async () => {
    mockApi({ [`GET ${T}`]: { mine: [], handled: [ticket({ status: 'closed' })], desk: false }, [`GET ${T}/t9`]: { status: 404, body: { error: 'Ticket not found' } } });
    page('/o/acme/tickets?ticket=t9');
    expect(await (await inDialog('Help ticket')).findByText('Ticket not found')).toBeInTheDocument();
  });
});

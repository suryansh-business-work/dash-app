import { formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition, member, ME } from './fixtures.ts';
import { Requests } from './Requests.tsx';

const M = '/api/o/acme/m/requests';
const MINE = `GET ${ME}/records/requests`;
const open = record({ title: 'A second screen', type: 'it', priority: 'high', status: 'open', neededBy: '2026-12-30', details: 'For the desk', managerDecision: 'approved', managerBy: 'Meera Iyer', managerNote: 'Please do' }, { id: 'q1', version: 3 });
const running = record({ title: 'A letter', type: 'letter', status: 'in-progress', assignee: 'Tom' }, { id: 'q2' });
const closed = record({ title: 'A parking place', type: 'admin', status: 'declined', decisionNote: 'All are taken' }, { id: 'q3' });
const page = (session = member) => renderPage(<Requests title="Requests" />, { definition, session });
const dialog = () => within(screen.getByRole('dialog'));
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Requests', () => {
  it('shows the answers and withdraws one', async () => {
    const api = mockApi({ [MINE]: { items: [open, running, closed] }, [`POST ${ME}/requests/q1/withdraw`]: { status: 409, body: { error: 'It is closed.' } } });
    page();
    expect(await screen.findByText('Approved by Meera Iyer')).toBeInTheDocument();
    for (const text of ['Please do', 'All are taken', formatDate('2026-12-30'), 'Tom']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Change' })).toHaveLength(1);
    expect(screen.getAllByRole('button', { name: 'Withdraw' })).toHaveLength(2);
    expect(screen.queryByText('Everyone’s requests')).not.toBeInTheDocument();
    const withdraw = async (answer: string) => {
      await userEvent.click(screen.getAllByRole('button', { name: 'Withdraw' })[0]!);
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: answer }));
      await gone();
    };
    await withdraw('Cancel');
    expect(api.to(`POST ${ME}/requests/q1/withdraw`)).toHaveLength(0);
    await withdraw('Withdraw');
    expect(await screen.findByText('It is closed.', undefined, { timeout: 10_000 })).toBeInTheDocument();
    expect(api.to(MINE)).toHaveLength(1);
    api.set(`POST ${ME}/requests/q1/withdraw`, {});
    await withdraw('Withdraw');
    await waitFor(() => expect(api.to(MINE)).toHaveLength(2));
  });

  it('sends a new one', async () => {
    const api = mockApi({ [MINE]: { items: [] }, [`POST ${M}`]: { status: 201, body: open } });
    page();
    expect(await screen.findByText('You have not asked for anything yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New request' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Send request' }));
    expect(await dialog().findByText('Say what you need.')).toBeInTheDocument();
    expect(dialog().getByText('Choose a type.')).toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText(/What you need/), 'A chair');
    await userEvent.click(dialog().getByRole('combobox', { name: /^For/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'IT' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Send request' }));
    await gone();
    expect(api.to(`POST ${M}`)[0]!.body).toEqual({ values: { title: 'A chair', type: 'it', priority: 'medium', neededBy: null, details: '' } });
  });

  it('changes an open one, with the server’s word at the field', async () => {
    const api = mockApi({ [MINE]: { items: [open] }, [`PUT ${M}/q1`]: { status: 422, body: { error: 'Check the fields.', fields: { neededBy: 'Too soon' } } } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Change' }));
    expect(dialog().getByLabelText(/What you need/)).toHaveValue('A second screen');
    fireEvent.change(dialog().getByLabelText('Needed by'), { target: { value: '2026-12-31' } });
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await dialog().findByText('Too soon')).toBeInTheDocument();
    expect(api.to(`PUT ${M}/q1`)[0]!.body).toMatchObject({ version: 3, values: { title: 'A second screen', neededBy: '2026-12-31' } });
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
  });

  it('lists everyone’s for whoever runs the desk', async () => {
    mockApi({ [MINE]: { items: [] }, [`GET ${M}`]: { items: [running], total: 1, page: 1, pageSize: 25 } });
    page(sessionAs('employee', 'admin'));
    expect(await screen.findByRole('heading', { name: 'Everyone’s requests' })).toBeInTheDocument();
    expect(await screen.findByText('A letter')).toBeInTheDocument();
  });
});

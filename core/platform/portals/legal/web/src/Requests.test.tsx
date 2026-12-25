import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition, LEGAL, M, member, page } from './fixtures.ts';
import { Requests } from './Requests.tsx';

const ask = record(
  { subject: 'Check the vendor NDA', requestNo: 'REQ-000001', kind: 'other', name: 'Ravi', email: 'ravi@acme.com', department: 'Sales', priority: 'high', neededBy: '2026-12-20', description: 'Before Friday, please.', status: 'new', raisedVia: 'portal' },
  { id: 'q1', version: 2 },
);
const open = (path = '/o/acme/requests') => renderPage(<Requests title="Requests to legal" />, { definition, session: member, path });
const last = () => screen.getAllByRole('dialog').at(-1)!;

describe('Requests to legal', () => {
  it('takes a new request in the name of whoever is signed in', async () => {
    const api = mockApi({ [`GET ${M}/legal-requests`]: page([]), [`POST ${LEGAL}/requests`]: ask });
    open();
    expect(await screen.findByText('Nobody has asked for anything yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New request' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'New request' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Send request' }));
    expect(await within(last()).findByText('Say what you need in a line')).toBeInTheDocument();
    fireEvent.change(within(last()).getByLabelText('What do you need?'), { target: { value: 'Check the vendor NDA' } });
    fireEvent.change(within(last()).getByLabelText('Details'), { target: { value: 'Before Friday, please.' } });
    await userEvent.click(within(last()).getByRole('combobox', { name: /Kind/ }));
    await userEvent.click((await screen.findAllByRole('option'))[0]!);
    await userEvent.click(within(last()).getByRole('button', { name: 'More options' }));
    await userEvent.click(within(last()).getByRole('combobox', { name: /Priority/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'High' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Send request' }));
    expect(await screen.findByRole('heading', { name: 'Check the vendor NDA' })).toBeInTheDocument();
    expect(api.to(`POST ${LEGAL}/requests`)[0]?.body).toMatchObject({
      subject: 'Check the vendor NDA', name: 'Asha Rao', email: 'nisha@acme.com', priority: 'high', description: 'Before Friday, please.',
    });
  });

  it('gives a request to somebody, answers and links it', async () => {
    const done = {
      ...record({ ...ask.values, status: 'done', assignee: 'nisha@acme.com', answer: 'It is fine.', closedAt: '2026-12-18T10:00:00Z', neededBy: null, contract: 'c1', document: 'd1', priority: null }, { id: 'q1', version: 3 }),
      refs: { contract: { id: 'c1', title: 'Office lease', module: 'contracts' }, document: { id: 'd1', title: 'Vendor NDA', module: 'documents' } },
    };
    const api = mockApi({
      [`GET ${M}/legal-requests`]: page([ask]),
      [`GET ${M}/contracts`]: page([record({ title: 'Office lease' }, { id: 'c1' })]),
      [`GET ${M}/documents`]: page([]),
      'GET /api/o/acme/staff': { items: [{ email: 'nisha@acme.com', name: 'Nisha Rao', role: 'member' }] },
      [`PUT ${LEGAL}/requests/q1`]: done,
    });
    open();
    await userEvent.click(await screen.findByText('Check the vendor NDA'));
    expect(screen.getByText('Ravi · ravi@acme.com · Sales')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Update' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Update' }));
    await userEvent.click(within(last()).getByRole('combobox', { name: /Status/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Done' }));
    await userEvent.click(within(last()).getByRole('combobox', { name: /Priority/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Low' }));
    await userEvent.click(within(last()).getByRole('combobox', { name: /Handled by/ }));
    await userEvent.click(await screen.findByRole('option', { name: /Nisha Rao/ }));
    await userEvent.click(within(last()).getByRole('combobox', { name: /Contract/ }));
    await userEvent.click(await screen.findByRole('option', { name: /Office lease/ }));
    fireEvent.change(within(last()).getByLabelText('Answer'), { target: { value: 'It is fine.' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('It is fine.')).toBeInTheDocument();
    expect(api.to(`PUT ${LEGAL}/requests/q1`)[0]?.body).toEqual({ status: 'done', priority: 'low', assignee: 'nisha@acme.com', answer: 'It is fine.', contract: 'c1', document: '', version: 2 });
    expect(screen.getByText('Office lease')).toBeInTheDocument();
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Update' }));
    await userEvent.clear(await within(last()).findByDisplayValue(/Nisha Rao/));
    await userEvent.click(within(last()).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${LEGAL}/requests/q1`)).toHaveLength(2));
    expect(api.to(`PUT ${LEGAL}/requests/q1`)[1]?.body).toMatchObject({ assignee: '', contract: 'c1', document: 'd1', priority: 'normal' });
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when the request in the address is gone', async () => {
    mockApi({ [`GET ${M}/legal-requests`]: page([]), [`GET ${M}/legal-requests/q9`]: { status: 404, body: { error: 'No such request' } } });
    open('/o/acme/requests?open=q9');
    expect(await screen.findByText('No such request')).toBeInTheDocument();
  });
});

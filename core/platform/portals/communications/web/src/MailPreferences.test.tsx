import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, M, member } from './fixtures.ts';
import { MailPreferences } from './MailPreferences.tsx';

const SUMMARY = `${API}/preferences/summary`;
const PERSON = `${API}/preferences/person`;
const summary = {
  range_days: 30, people_opted_out: 3, people_opted_out_all: 1, opt_outs: 5, opt_ins: 2,
  by_category: [{ category: 'marketing', opted_out_now: 3, opt_outs: 4, opt_ins: 1 }, { category: 'service', opted_out_now: 0, opt_outs: 1, opt_ins: 1 }],
  by_source: [{ key: 'email', count: 4 }, { key: 'portal', count: 3 }],
};
const change = record({ email: 'ravi@acme.com', category: 'marketing', channel: 'email', subscribed: false, origin: 'email', reason: 'too-many' }, { id: 'p1' });
const routes = {
  [`GET ${SUMMARY}`]: summary,
  [`GET ${M}/preference-changes`]: { items: [change], total: 1, page: 1, pageSize: 25 },
};
const open = () => renderPage(<MailPreferences title="Mail preferences" />, { definition, session: member });

describe('Mail preferences', () => {
  it('shows the summary, by category and by source, and switches channel and window', async () => {
    const api = mockApi(routes);
    open();
    expect(await screen.findByText('People opted out now')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'By category' })).toHaveTextContent('Marketing');
    expect(within(screen.getByRole('list', { name: 'Where changes came from' })).getByText('Email link')).toBeInTheDocument();
    expect(api.to(`GET ${SUMMARY}`)[0]?.query.get('channel')).toBe('email');
    await userEvent.click(screen.getByRole('button', { name: 'WhatsApp' }));
    expect(api.to(`GET ${SUMMARY}`).at(-1)?.query.get('channel')).toBe('whatsapp');
    expect(api.to(`GET ${M}/preference-changes`).at(-1)?.query.get('f.channel')).toBe('whatsapp');
    await userEvent.click(screen.getByRole('button', { name: 'SMS' }));
    await userEvent.click(screen.getByRole('button', { name: 'Record a change' }));
    expect(within(screen.getByRole('dialog')).getByText('SMS to this number obey the change.')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: '365 days' }));
    expect(api.to(`GET ${SUMMARY}`).at(-1)?.query.get('days')).toBe('365');
  });

  it('looks up one person', async () => {
    const api = mockApi({
      ...routes,
      [`GET ${PERSON}`]: {
        email: 'ravi@acme.com', channel: 'email', history: [change],
        categories: [{ category: 'marketing', optional: true, subscribed: false, changedAt: '2026-12-10T10:00:00Z' }, { category: 'billing', optional: false, subscribed: true, changedAt: null }],
      },
    });
    open();
    await userEvent.type(await screen.findByLabelText('Email'), 'not-an-address');
    await userEvent.click(screen.getByRole('button', { name: 'Look up' }));
    expect(screen.getByText('Enter one valid email address')).toBeInTheDocument();
    expect(api.to(`GET ${PERSON}`)).toHaveLength(0);
    await userEvent.clear(screen.getByLabelText('Email'));
    await userEvent.type(screen.getByLabelText('Email'), 'Ravi@Acme.com');
    await userEvent.click(screen.getByRole('button', { name: 'Look up' }));
    const table = await screen.findByRole('table', { name: 'Preferences of ravi@acme.com' });
    expect(within(table).getByText('Switched off')).toBeInTheDocument();
    expect(within(table).getByText('Billing (always sent)')).toBeInTheDocument();
    expect(screen.getByText('1 change on record.')).toBeInTheDocument();
    expect(api.to(`GET ${PERSON}`)[0]?.query.get('email')).toBe('ravi@acme.com');
  });

  it('records a change, refusing to switch off mail that is always sent', async () => {
    const api = mockApi({ ...routes, [`POST ${API}/preferences`]: { status: 201, body: change } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Record a change' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Email/), 'ravi@acme.com');
    await userEvent.click(within(dialog).getByLabelText(/Category/));
    await userEvent.click(await screen.findByRole('option', { name: 'Billing (always sent)' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('This kind of email is sent whatever the preference says, so it cannot be switched off')).toBeInTheDocument();
    expect(api.to(`POST ${API}/preferences`)).toHaveLength(0);
    await userEvent.click(within(dialog).getByLabelText(/Category/));
    await userEvent.click(await screen.findByRole('option', { name: 'Marketing' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await userEvent.click(within(dialog).getByLabelText(/Reason/));
    await userEvent.click(await screen.findByRole('option', { name: 'Too many emails' }));
    await userEvent.click(within(dialog).getByRole('checkbox', { name: /Send the person a message/ }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/preferences`)[0]?.body).toEqual({
      email: 'ravi@acme.com', phone: '', name: '', category: 'marketing', channel: 'email', subscribed: false, origin: 'portal', reason: 'too-many', ref: '', note: '', confirm: true,
    });
    await waitFor(() => expect(api.to(`GET ${SUMMARY}`).length).toBeGreaterThan(1));
  });

  it("words each person's history, and says when one cannot be read", async () => {
    const person = (email: string, history: unknown[]) => ({ email, channel: 'email', history, categories: [{ category: 'marketing', optional: true, subscribed: true, changedAt: null }] });
    mockApi({
      ...routes,
      [`GET ${PERSON}`]: ({ query }: { query: URLSearchParams }) => {
        const email = query.get('email');
        if (email === 'gone@acme.com') return { status: 404, body: { error: 'No such person.' } };
        return person(email!, email === 'ravi@acme.com' ? [change, change] : []);
      },
    });
    open();
    const lookUp = async (email: string) => {
      await userEvent.clear(screen.getByLabelText('Email'));
      await userEvent.type(screen.getByLabelText('Email'), email);
      await userEvent.click(screen.getByRole('button', { name: 'Look up' }));
    };
    await screen.findByText('People opted out now');
    await lookUp('gone@acme.com');
    expect(await screen.findByText('No such person.')).toBeInTheDocument();
    await lookUp('asha@acme.com');
    expect(await screen.findByText('No change on record: this person receives everything.')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Preferences of asha@acme.com' })).toHaveTextContent('Receives');
    await lookUp('ravi@acme.com');
    expect(await screen.findByText('2 changes on record.')).toBeInTheDocument();
  });

  it('says when no change came in, and names an unknown source as it is', async () => {
    const api = mockApi({ ...routes, [`GET ${SUMMARY}`]: { ...summary, by_source: [] } });
    const view = open();
    expect(await screen.findByText('No change in this period.')).toBeInTheDocument();
    view.unmount();
    api.set(`GET ${SUMMARY}`, { ...summary, by_source: [{ key: 'crm', count: 2 }] });
    open();
    expect(within(await screen.findByRole('list', { name: 'Where changes came from' })).getByText('crm')).toBeInTheDocument();
  });

  it('records a switch back on for the person looked up, with no reason', async () => {
    const api = mockApi({
      ...routes,
      [`GET ${PERSON}`]: { email: 'ravi@acme.com', channel: 'email', history: [change], categories: [] },
      [`POST ${API}/preferences`]: { status: 201, body: change },
    });
    open();
    await userEvent.type(await screen.findByLabelText('Email'), 'ravi@acme.com');
    await userEvent.click(screen.getByRole('button', { name: 'Look up' }));
    await screen.findByText('1 change on record.');
    await userEvent.click(screen.getByRole('button', { name: 'Record a change' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByLabelText(/Email/)).toHaveValue('ravi@acme.com');
    await userEvent.click(within(dialog).getByLabelText(/Reason/));
    await userEvent.click(await screen.findByRole('option', { name: 'Privacy' }));
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Switched off' }));
    expect(within(dialog).getByRole('switch', { name: 'Receives this kind of email' })).toBeChecked();
    expect(within(dialog).queryByLabelText(/Reason/)).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/preferences`)[0]?.body).toMatchObject({ email: 'ravi@acme.com', subscribed: true, reason: '' });
  });

  it('asks for the number when the change is about WhatsApp', async () => {
    const api = mockApi({ ...routes, [`POST ${API}/preferences`]: { status: 201, body: change } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'WhatsApp' }));
    await userEvent.click(screen.getByRole('button', { name: 'Record a change' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Email/), 'ravi@acme.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Enter the number this is about')).toBeInTheDocument();
    expect(api.to(`POST ${API}/preferences`)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText(/WhatsApp number/), '+91 98765 43210');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/preferences`)[0]?.body).toMatchObject({ channel: 'whatsapp', phone: '+91 98765 43210', subscribed: false });
  });

  it('closes the change form on Cancel without saving', async () => {
    const api = mockApi(routes);
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Record a change' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/preferences`)).toHaveLength(0);
  });

  it('shows a failed summary', async () => {
    mockApi({ ...routes, [`GET ${SUMMARY}`]: { status: 500, body: { error: 'The database is not answering.' } } });
    open();
    expect(await screen.findByText('The database is not answering.')).toBeInTheDocument();
  });
});

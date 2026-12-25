import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { Alerts } from './Alerts.tsx';
import { admin, definition, FIN, M, member, toast } from './fixtures.ts';

const list = `GET ${M('alert-rules')}`;
const slackRule = record({ name: 'Stuck refunds', event: 'refund-stuck', channel: 'slack', destination: 'C02ALERTS', destinationName: 'alerts', enabled: true }, { id: 'a1', version: 3 });
const mailRule = record({ name: 'Big payouts', event: 'transfer-failed', channel: 'email', destination: 'cfo@acme.com', minAmount: 500, enabled: false }, { id: 'a2', version: 1 });
const old = record({ name: 'Old', event: 'order-failed', channel: 'slack', destination: '#finance' }, { id: 'a3' });
const page = { items: [slackRule, mailRule], total: 2, page: 1, pageSize: 25 };
const channels = `GET ${FIN}/slack/channels`;
const workspace = { team: 'Acme', channels: [
  { id: 'C01BUILDS', name: 'builds', private: false, member: true },
  { id: 'C02ALERTS', name: 'alerts', private: true, member: true },
  { id: 'C03NEW', name: 'new-things', private: false, member: false },
] };
const show = (session = admin) => renderPage(<Alerts title="Alert settings" />, { session, definition });
const pick = async (box: HTMLElement, label: string, option: string) => {
  await userEvent.click(within(box).getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Alerts', () => {
  const test = `POST ${FIN}/alert-rules/a1/test`;

  it('lists the alerts with where each goes, and sends a test', async () => {
    const api = mockApi({ [list]: page, [test]: { to: 'C02ALERTS', channel: 'slack' } });
    show();
    const table = await screen.findByRole('table', { name: 'Alerts' });
    expect(within(table).getByText('Slack: #alerts')).toBeInTheDocument();
    expect(within(table).getByText('Email: cfo@acme.com')).toBeInTheDocument();
    expect(within(table).getByText('Off')).toBeInTheDocument();
    const send = () => userEvent.click(within(table).getByRole('button', { name: 'Send a test of Stuck refunds' }));
    await send();
    await toast('A test of Stuck refunds is on its way.');
    api.set(test, { status: 422, body: { error: 'A test went out a moment ago. Try again in a minute.' } });
    await send();
    await toast('A test went out a moment ago. Try again in a minute.');
  });

  it('says so when no alert is set up', async () => {
    mockApi({ [list]: { items: [], total: 0, page: 1, pageSize: 25 } });
    show();
    expect(await screen.findByText('No alert is set up.')).toBeInTheDocument();
  });

  it('keeps members to reading', async () => {
    mockApi({ [list]: page });
    show(member);
    await screen.findByRole('table', { name: 'Alerts' });
    expect(screen.getByText(/Only an owner or admin/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Send a test|Add an alert|Edit|Delete/ })).not.toBeInTheDocument();
  });

  it('adds an alert to a Slack channel chosen from the workspace', async () => {
    const created = `POST ${M('alert-rules')}`;
    const api = mockApi({ [list]: page, [channels]: workspace, [created]: slackRule });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Add an alert' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Name this alert.')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter an email address.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Failed transfers');
    await pick(dialog, 'When', 'A transfer fails');
    await pick(dialog, 'Send it by', 'Slack');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Choose a Slack channel.')).toBeInTheDocument();
    await pick(dialog, 'Slack channel', '#alerts (private)');
    await userEvent.type(within(dialog).getByLabelText('Only from'), '250');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await gone();
    expect(api.to(created)[0]?.body).toEqual({ values: { name: 'Failed transfers', event: 'transfer-failed', channel: 'slack', destination: 'C02ALERTS', destinationName: 'alerts', minAmount: 250, enabled: true } });
  });

  it('marks a channel the app has not joined and clears the address when the channel changes', async () => {
    mockApi({ [list]: page, [channels]: workspace });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Add an alert' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Email address'), 'a@b.co');
    await pick(dialog, 'Send it by', 'WhatsApp');
    expect(within(dialog).getByLabelText('WhatsApp number')).toHaveValue('');
    await userEvent.type(within(dialog).getByLabelText('WhatsApp number'), '12');
    await userEvent.type(within(dialog).getByLabelText('Name'), 'N');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Enter a WhatsApp number with its country code.')).toBeInTheDocument();
    await pick(dialog, 'Send it by', 'Slack');
    await userEvent.click(within(dialog).getByLabelText('Slack channel'));
    expect(await screen.findByRole('option', { name: '#new-things (add the app to it first)' })).toBeInTheDocument();
  });

  it('says what is wrong with the workspace and tries again', async () => {
    const api = mockApi({ [list]: { items: [old], total: 1, page: 1, pageSize: 25 }, [channels]: { status: 502, body: { error: 'Slack is not connected.' } } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Old' }));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('Slack is not connected.')).toBeInTheDocument();
    // The channel saved earlier can still be seen, though the workspace cannot be read.
    await userEvent.click(within(dialog).getByLabelText('Slack channel'));
    await userEvent.click(await screen.findByRole('option', { name: '#finance' }));
    api.set(channels, workspace);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(within(dialog).queryByText('Slack is not connected.')).not.toBeInTheDocument());
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
  });

  it('edits an alert with the version that was read', async () => {
    const one = `${M('alert-rules')}/a2`;
    const api = mockApi({ [list]: page, [`GET ${one}`]: mailRule, [`PUT ${one}`]: mailRule });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Big payouts' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByLabelText('Email address')).toHaveValue('cfo@acme.com');
    expect(within(dialog).getByLabelText('Only from')).toHaveValue('500');
    await userEvent.click(within(dialog).getByLabelText('On'));
    await userEvent.clear(within(dialog).getByLabelText('Only from'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await gone();
    expect(api.to(`PUT ${one}`)[0]?.body).toEqual({
      values: { name: 'Big payouts', event: 'transfer-failed', channel: 'email', destination: 'cfo@acme.com', destinationName: '', minAmount: null, enabled: true },
      version: 1,
    });
  });

  it('keeps the name of a channel that was not changed', async () => {
    const one = `${M('alert-rules')}/a1`;
    const api = mockApi({ [list]: page, [channels]: { status: 502, body: { error: 'Slack is not connected.' } }, [`GET ${one}`]: slackRule, [`PUT ${one}`]: slackRule });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Stuck refunds' }));
    const dialog = await screen.findByRole('dialog');
    await within(dialog).findByText('Slack is not connected.');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await gone();
    expect(api.to(`PUT ${one}`)[0]?.body).toMatchObject({ values: { destination: 'C02ALERTS', destinationName: 'alerts' } });
  });

  it('deletes an alert after a question, and says why it could not', async () => {
    const one = `${M('alert-rules')}/a2`;
    const api = mockApi({ [list]: page, [`DELETE ${one}`]: { status: 409, body: { error: 'Someone changed it.' } } });
    show();
    const remove = async (answer: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Delete Big payouts' }));
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete “Big payouts”?' })).getByRole('button', { name: answer }));
      await gone();
    };
    await remove('Cancel');
    expect(api.to(`DELETE ${one}`)).toHaveLength(0);
    await remove('Delete');
    await toast('Someone changed it.');
    api.set(`DELETE ${one}`, {});
    await remove('Delete');
    await waitFor(() => expect(api.to(`DELETE ${one}`)).toHaveLength(2));
  });
});

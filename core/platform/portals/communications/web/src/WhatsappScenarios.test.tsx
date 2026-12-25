import { late, mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { ProviderTemplate } from './deskApi.ts';
import { API, definition, member } from './fixtures.ts';
import type { Scenario } from './whatsappApi.ts';
import { WhatsappScenarios } from './WhatsappScenarios.tsx';

const LIST = `GET ${API}/whatsapp/scenarios`;
const CATALOGUE = `GET ${API}/whatsapp/catalogue`;
const PREVIEW = `POST ${API}/whatsapp/scenarios/preview`;
const boss = sessionAs('communications', 'admin', 'boss@acme.com');
const template = (id: string, name: string, more: Partial<ProviderTemplate> = {}): ProviderTemplate => ({
  id, name, language: 'en', category: 'utility', status: 'approved', reason: '', header: '', headerText: '', body: 'Hi {{1}}, {{2}} left.', footer: '', buttons: [], variables: ['1', '2'], connection: 'Main', provider: 'meta', updatedAt: '2026-12-10T10:00:00Z', ...more,
});
const templates = [template('a', 'order_update'), template('b', 'photo_news', { header: 'image', variables: [], connection: '' }), template('c', 'signin', { category: 'authentication' })];
const happenings = [
  { id: 'order-shipped', group: 'Orders', label: 'An order is on its way', ready: 'Hello Asha, it is on its way.', vars: [{ key: 'name', label: 'Customer', sample: 'Asha' }, { key: 'number', label: 'Order number', sample: '1042' }] },
  { id: 'refund-paid', group: 'Payments', label: 'A refund was paid', ready: 'Hello Asha, we paid your refund.', byEmail: true, vars: [] },
  { id: 'invoice-paid', group: 'Invoices', label: 'An invoice is paid', ready: 'Hello Asha, thank you.', vars: [{ key: 'name', label: 'Customer', sample: 'Asha' }] },
];
const shipped: Scenario = {
  id: 's1', version: 3, name: 'Shipped', event: 'order-shipped', enabled: true, template: 'a', templateName: 'order_update', vars: { 1: '{{name}}', 2: 'Order {{number}}' }, mediaUrl: '', audience: 'person', numbers: '',
  sent: 5, lastAt: '2026-12-18T10:00:00Z', updatedAt: '2026-12-10T10:00:00Z', updatedBy: 'boss@acme.com',
};
const paid: Scenario = { ...shipped, id: 's2', name: 'Paid', event: 'invoice-paid', enabled: false, template: 'gone', templateName: '', audience: 'team', numbers: '+919876543210, +447946095800', sent: 0, lastAt: null };
const look = { preview: { text: 'Hi Asha, Order 1042 left.', header: '', headerText: '', footer: '', buttons: [], mediaUrl: '' }, errors: {}, warnings: ['WhatsApp is paused in the sending rules.'] };

const open = (items: Scenario[] = [shipped, paid], session = boss, offers: ProviderTemplate[] = templates) => {
  const api = mockApi({ [LIST]: { items, happenings, picture: '' }, [CATALOGUE]: { items: offers, counts: {} } });
  renderPage(<WhatsappScenarios title="WhatsApp scenarios" />, { definition, session });
  return api;
};
const dialog = () => within(screen.getByRole('dialog'));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const choose = async (label: string | RegExp, option: string | RegExp) => {
  await userEvent.click(dialog().getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const press = (name: string) => userEvent.click(dialog().getByRole('button', { name }));
const start = async () => {
  const add = screen.getByRole('button', { name: 'New scenario' });
  await waitFor(() => expect(add).toBeEnabled());
  await userEvent.click(add);
};

describe('WhatsApp scenarios', () => {
  it('lists them by what they are about, to look at only for members', async () => {
    open(undefined, member);
    const orders = await screen.findByRole('list', { name: 'Orders' });
    expect(orders).toHaveTextContent('An order is on its way: order_update, to the person it is about');
    expect(orders).toHaveTextContent(/5 written, the last /);
    const invoices = screen.getByRole('list', { name: 'Invoices' });
    expect(invoices).toHaveTextContent('An invoice is paid: no template yet, to 2 of the team');
    expect(invoices).toHaveTextContent('Nothing sent yet');
    expect(screen.getByRole('switch', { name: 'Send: Shipped' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: /^(New|Change|Delete)/ })).not.toBeInTheDocument();
    expect(screen.getByText(/Only owners and admins/)).toBeInTheDocument();
  });

  it('switches one off and on, and says why it cannot', async () => {
    const api = open();
    const PUT = `PUT ${API}/whatsapp/scenarios/s1`;
    api.set(PUT, { items: [{ ...shipped, enabled: false, version: 4 }], happenings });
    const toggle = await screen.findByRole('switch', { name: 'Send: Shipped' });
    await waitFor(() => expect(toggle).toBeEnabled());
    await userEvent.click(toggle);
    await waitFor(() => expect(screen.getByRole('switch', { name: 'Send: Shipped' })).not.toBeChecked());
    const { id, version, templateName, sent, lastAt, updatedAt, updatedBy, ...body } = shipped;
    expect(api.to(PUT)[0]!.body).toEqual({ version: 3, scenario: { ...body, enabled: false } });
    api.set(PUT, { status: 422, body: { error: 'Check the form.', fields: { template: 'Choose an approved template' } } });
    await userEvent.click(screen.getByRole('switch', { name: 'Send: Shipped' }));
    expect(await screen.findByText('Check the form. Choose an approved template')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Send: Shipped' })).not.toBeChecked();
    api.set(PUT, () => { throw new Error('offline'); });
    await userEvent.click(screen.getByRole('switch', { name: 'Send: Shipped' }));
    await waitFor(() => expect(screen.queryByText(/Choose an approved template/)).not.toBeInTheDocument());
  });

  it('writes a new one with what the event says, seen before it is saved', async () => {
    const api = open([]);
    expect(await screen.findByText('No scenarios yet.')).toBeInTheDocument();
    await start();
    await press('Save');
    expect(await dialog().findByText('Give it a name')).toBeInTheDocument();
    expect(dialog().getByText('Choose what starts it')).toBeInTheDocument();
    expect(dialog().getByText('Choose an approved template')).toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText(/^Name/), 'On its way');
    await userEvent.click(dialog().getByRole('combobox', { name: /Approved template/ }));
    expect((await screen.findAllByRole('option')).map((o) => o.textContent)).toEqual(['order_update (en, Main)', 'photo_news (en)']);
    await userEvent.click(screen.getByRole('option', { name: /order_update/ }));
    expect(dialog().getByText(/^Choose when it is sent/)).toBeInTheDocument();
    await choose(/^When/, 'Payments: A refund was paid');
    expect(dialog().getByText(/^It goes to the number Customers has/)).toBeInTheDocument();
    await choose(/^When/, 'Orders: An order is on its way');
    expect(dialog().queryByText(/^It goes to the number Customers has/)).not.toBeInTheDocument();
    await choose('Add to 1', 'Customer (Asha)');
    expect(dialog().getByLabelText('Value of 1')).toHaveValue('{{name}}');
    api.set(PREVIEW, { preview: null, errors: { vars: 'Fill in every value' }, warnings: [] });
    await press('Preview');
    expect(await dialog().findByText('Fill in every value')).toBeInTheDocument();
    expect(dialog().getByLabelText('Value of 2')).toHaveAttribute('aria-invalid', 'true');
    await userEvent.type(dialog().getByLabelText('Value of 2'), 'Order ');
    await choose('Add to 2', 'Order number (1042)');
    api.set(PREVIEW, look);
    await press('Preview');
    expect(await dialog().findByRole('figure')).toHaveTextContent('Hi Asha, Order 1042 left.');
    expect(dialog().getByText('WhatsApp is paused in the sending rules.')).toBeInTheDocument();
    const POST = `POST ${API}/whatsapp/scenarios`;
    api.set(POST, { status: 422, body: { error: 'Check the form.', fields: { vars: 'Nothing is known for city' } } });
    await press('Save');
    expect(await dialog().findByText('Check the form. Nothing is known for city')).toBeInTheDocument();
    api.set(POST, { status: 201, body: { items: [shipped], happenings } });
    await press('Save');
    expect(await screen.findByText('"On its way" is sent from now on.')).toBeInTheDocument();
    await closed();
    expect(screen.getByText('Shipped')).toBeInTheDocument();
    expect(api.to(POST).at(-1)!.body).toEqual({ name: 'On its way', event: 'order-shipped', enabled: true, template: 'a', vars: { 1: '{{name}}', 2: 'Order {{number}}' }, mediaUrl: '', audience: 'person', numbers: '' });
  });

  it('sends a picture to the team', async () => {
    const api = open([]);
    await screen.findByText('No scenarios yet.');
    await start();
    await userEvent.type(dialog().getByLabelText(/^Name/), 'For us');
    await choose(/^When/, 'Invoices: An invoice is paid');
    await choose(/Approved template/, 'photo_news (en)');
    await userEvent.click(dialog().getByRole('radio', { name: 'Numbers of the team' }));
    const numbers = dialog().getByLabelText(/^Numbers/, { selector: 'textarea' });
    await userEvent.type(numbers, '12');
    await userEvent.type(dialog().getByLabelText(/^Address of the image/), 'http://x');
    await press('Save');
    expect(await dialog().findByText('Enter 1 to 10 numbers with their country code')).toBeInTheDocument();
    expect(dialog().getByText('Enter the https address of the file')).toBeInTheDocument();
    fireEvent.change(numbers, { target: { value: '+91 98765 43210\n+44 7946 095800' } });
    fireEvent.change(dialog().getByLabelText(/^Address of the image/), { target: { value: 'https://acme.com/a.png' } });
    api.set(PREVIEW, { preview: null, errors: { template: 'The provider has not approved this template' }, warnings: [] });
    await press('Preview');
    expect(await dialog().findByText('The provider has not approved this template')).toBeInTheDocument();
    api.set(PREVIEW, { ...look, preview: { ...look.preview, header: 'image', mediaUrl: 'https://acme.com/a.png' } });
    await press('Preview');
    expect(await dialog().findByRole('figure')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('switch', { name: 'Switched on' }));
    expect(dialog().queryByRole('figure')).not.toBeInTheDocument();
    api.set(`POST ${API}/whatsapp/scenarios`, { status: 201, body: { items: [paid], happenings } });
    await press('Save');
    expect(await screen.findByText('"For us" is saved and switched off.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/whatsapp/scenarios`)[0]!.body).toMatchObject({ audience: 'team', vars: {}, mediaUrl: 'https://acme.com/a.png', enabled: false });
  });

  it('changes one whose template is gone, and deletes one', async () => {
    const api = open([{ ...shipped, template: 'old', templateName: 'old_update' }, paid], boss, []);
    const change = await screen.findByRole('button', { name: 'Change: Shipped' });
    await userEvent.click(change);
    expect(dialog().getByText(/chosen before is not approved any more/)).toBeInTheDocument();
    expect(dialog().getByRole('combobox', { name: /Approved template/ })).toHaveTextContent('old_update');
    api.set(`PUT ${API}/whatsapp/scenarios/s1`, () => { throw new Error('offline'); });
    await press('Save');
    expect(await dialog().findByRole('alert')).toBeInTheDocument();
    await press('Cancel');
    await closed();
    await userEvent.click(screen.getByRole('button', { name: 'Change: Paid' }));
    expect(dialog().getByRole('combobox', { name: /Approved template/ })).toHaveTextContent('No longer there');
    await press('Cancel');
    await closed();
    await start();
    expect(dialog().getByText(/^No template is approved yet/)).toBeInTheDocument();
    await press('Cancel');
    await closed();
    await userEvent.click(screen.getByRole('button', { name: 'Delete: Shipped' }));
    await press('Cancel');
    await closed();
    const DELETE = `DELETE ${API}/whatsapp/scenarios/s1`;
    expect(api.to(DELETE)).toHaveLength(0);
    api.set(DELETE, { items: [paid], happenings });
    await userEvent.click(screen.getByRole('button', { name: 'Delete: Shipped' }));
    await press('Delete');
    await waitFor(() => expect(screen.queryByText('Shipped')).not.toBeInTheDocument());
  });

  it('says when they do not load', async () => {
    const api = mockApi({ [LIST]: { status: 500, body: { error: 'Not now.' } }, [CATALOGUE]: { status: 500, body: { error: 'No templates now.' } } });
    renderPage(<WhatsappScenarios title="WhatsApp scenarios" />, { definition, session: boss });
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    expect(await screen.findByText('No templates now.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New scenario' })).toBeDisabled();
    api.set(LIST, { items: [], happenings });
    await userEvent.click(screen.getAllByRole('button', { name: 'Try again' })[0]!);
    expect(await screen.findByText('No scenarios yet.')).toBeInTheDocument();
  });

  it('sends ready-made texts for approval, one after the other', async () => {
    const api = open([{ ...shipped, enabled: false, waiting: { status: 'pending-approval', note: '' } }]);
    const account = (id: string, writes: string, isDefault = false) => ({ id, name: id, provider: 'Meta', works: true, isDefault, templates: { writes } });
    api.set(`GET ${API}/whatsapp/accounts`, { items: [account('old', 'It cannot.'), account('second', ''), account('main', '', true)] });
    const READY = `POST ${API}/whatsapp/scenarios/ready`;
    const PICTURE = `PUT ${API}/whatsapp/scenarios/picture`;
    expect(await screen.findByText('It switches itself on once WhatsApp approved its text.')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Send: Shipped' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Ready-made' }));
    // What has a scenario is not offered again.
    expect(await screen.findByText('Hello Asha, thank you.')).toBeInTheDocument();
    expect(dialog().queryByText('Hello Asha, it is on its way.')).not.toBeInTheDocument();
    expect(dialog().getByRole('button', { name: 'Send for approval' })).toBeDisabled();
    await userEvent.click(dialog().getByRole('checkbox', { name: 'All of them' }));
    await userEvent.click(dialog().getByRole('checkbox', { name: 'All of them' }));
    expect(dialog().getByRole('checkbox', { name: 'Payments: A refund was paid' })).not.toBeChecked();
    await userEvent.click(dialog().getByRole('checkbox', { name: 'Payments: A refund was paid' }));
    await userEvent.click(dialog().getByRole('checkbox', { name: 'Payments: A refund was paid' }));
    await userEvent.click(dialog().getByRole('checkbox', { name: 'All of them' }));
    await userEvent.type(dialog().getByLabelText('Picture above the texts'), 'https://acme.com/a.png');
    const waits = { ...paid, id: 's3', event: 'invoice-paid', waiting: { status: 'rejected', note: 'Too short' } };
    const now = { items: [shipped, waits], happenings, picture: 'https://acme.com/a.png' };
    api.set(PICTURE, { ...now, items: [shipped] });
    // Nothing goes, so it stays open.
    const slow = late({ status: 503, body: { error: 'Not now' } });
    api.set(READY, slow.route);
    await userEvent.click(dialog().getByRole('checkbox', { name: 'Invoices: An invoice is paid' }));
    await press('Send for approval');
    expect(await dialog().findByRole('status')).toHaveTextContent('Sending 1 of 1: A refund was paid');
    slow.come();
    expect(await dialog().findByText('A refund was paid: Not now')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('checkbox', { name: 'All of them' }));
    api.set(READY, (r: { body: unknown }) => ((r.body as { event: string }).event === 'refund-paid' ? { status: 400, body: { error: 'The name is taken' } } : now));
    await press('Send for approval');
    expect(await dialog().findByText('A refund was paid: The name is taken')).toBeInTheDocument();
    expect(api.to(PICTURE)[0]!.body).toEqual({ picture: 'https://acme.com/a.png' });
    expect(api.to(READY).slice(1).map((r) => r.body)).toEqual([{ event: 'refund-paid', connection: 'main' }, { event: 'invoice-paid', connection: 'main' }]);
    expect(dialog().queryByRole('checkbox', { name: 'Invoices: An invoice is paid' })).not.toBeInTheDocument();
    api.set(READY, { ...now, items: [...now.items, { ...waits, id: 's4', event: 'refund-paid', waiting: { status: 'draft', note: '' } }] });
    await press('Send for approval');
    await closed();
    expect(api.to(PICTURE)).toHaveLength(1);
    expect(screen.getByText(/did not approve its text: Too short\. Change it/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ready-made' }));
    expect(await dialog().findByText('Everything has its scenario already.')).toBeInTheDocument();
  });

  it('offers the picture of the ready-made ones for a template with a picture', async () => {
    const api = open([]);
    api.set(LIST, { items: [], happenings, picture: 'https://acme.com/a.png' });
    renderPage(<WhatsappScenarios title="Again" />, { definition, session: boss });
    await waitFor(() => expect(screen.getAllByText('No scenarios yet.')).toHaveLength(2));
    const add = screen.getAllByRole('button', { name: 'New scenario' })[1]!;
    await waitFor(() => expect(add).toBeEnabled());
    await userEvent.click(add);
    await choose(/Approved template/, 'photo_news (en)');
    expect(dialog().getByText('Empty shows the picture of the ready-made scenarios.')).toBeInTheDocument();
  });

  it('says when nothing can send the ready-made texts', async () => {
    const api = open([]);
    api.set(`GET ${API}/whatsapp/accounts`, { status: 500, body: { error: 'down' } });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Ready-made' })).toBeEnabled());
    await userEvent.click(screen.getByRole('button', { name: 'Ready-made' }));
    expect(await screen.findByText('down')).toBeInTheDocument();
    api.set(`GET ${API}/whatsapp/accounts`, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText(/^No connection can send templates/)).toBeInTheDocument();
  });
});

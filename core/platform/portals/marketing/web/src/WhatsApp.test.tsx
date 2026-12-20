import { formatMoney } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { API, definition, member, owner } from './fixtures.ts';
import { ButtonLinks, CostCard, TemplateField, templateProblem, type Cost, type Template } from './WhatsApp.tsx';

const template = (values: Partial<Template>): Template => ({
  id: 't1', name: 'spring', language: 'en', category: 'marketing', status: 'approved', reason: null, header: null, body: 'Hi {{1}}', footer: null, variables: 1, links: [], ...values,
});

function Field({ given = 0, start = '' }: Readonly<{ given?: number; start?: string }>) {
  const [value, setValue] = useState(start);
  return <TemplateField label="Template" value={value} given={given} onChange={setValue} helperText="Pick one" />;
}

describe('A WhatsApp template', () => {
  it('says what does not fit', () => {
    expect(templateProblem(template({}), 1)).toBe('');
    expect(templateProblem(template({ variables: null }), 4)).toBe('');
    expect(templateProblem(template({}), 0)).toBe('It needs 1 value, and 0 are written below.');
    expect(templateProblem(template({ variables: 2 }), 1)).toBe('It needs 2 values, and 1 is written below.');
    expect(templateProblem(template({ status: 'rejected', reason: 'Too pushy' }), 1)).toBe('WhatsApp has not approved this template: it is refused (Too pushy).');
    expect(templateProblem(template({ status: 'other' }), 1)).toBe('WhatsApp has not approved this template: it is not ready.');
  });

  it('is picked from the list, with its text and what is missing', async () => {
    mockApi({ [`GET ${API}/whatsapp/templates`]: { items: [template({ id: 't0', language: 'hi', status: 'pending' }), template({ footer: 'Acme' }), template({ id: 't2', name: 'autumn', status: 'paused', body: null }), template({ id: 't3', name: 'winter', body: 'Warm {{1}}', header: 'image' })] } });
    renderPage(<Field />, { definition, session: owner });
    const box = screen.getByRole('combobox', { name: 'Template' });
    await userEvent.click(box);
    await userEvent.click(await screen.findByRole('option', { name: 'spring' }));
    expect(box).toHaveValue('spring');
    expect(screen.getByText((_, e) => e?.tagName === 'P' && e.textContent === 'Hi {{1}}\nAcme')).toBeInTheDocument();
    expect(screen.getByText('It needs 1 value, and 0 are written below.')).toBeInTheDocument();
    await userEvent.clear(box);
    await userEvent.type(box, 'autumn');
    expect(screen.getByText('WhatsApp has not approved this template: it is paused.')).toBeInTheDocument();
    await userEvent.clear(box);
    await userEvent.type(box, 'winter');
    expect(screen.getByText('Warm {{1}}')).toBeInTheDocument();
    expect(screen.getByText(/^It starts with a picture\./)).toBeInTheDocument();
  });
});

describe('The buttons of a WhatsApp template', () => {
  const base = 'https://m.example.com/api/p/acme/c/{{1}}';
  const button = (index: number, text: string, more: object) => ({ index, text, url: 'https://shop.example/', personal: true, ours: false, ...more });
  const Buttons = ({ error }: Readonly<{ error?: string }>) => {
    const [value, setValue] = useState('');
    return <><ButtonLinks template="spring" value={value} onChange={setValue} error={error} /><output>{value}</output></>;
  };

  it('asks for the page of each counted button and the end of the others', async () => {
    mockApi({ [`GET ${API}/whatsapp/templates`]: { buttonBase: base, items: [template({ links: [button(0, 'Buy', { ours: true }), button(2, 'Track', {}), button(3, 'Help', { personal: false })] })] } });
    renderPage(<Buttons error="Keep it shorter" />, { definition, session: owner });
    await userEvent.type(await screen.findByLabelText('Page the button “Buy” opens'), 'https://');
    expect(screen.getByRole('status').textContent).toBe('https://\n');
    await userEvent.type(screen.getByLabelText('End of the address of “Track”'), 'a1');
    expect(screen.getByRole('status')).toHaveTextContent('a1');
    await userEvent.type(screen.getByLabelText('Page the button “Buy” opens'), 'acme.com');
    expect(screen.getByRole('status').textContent).toBe('https://acme.com\na1');
    expect(screen.getByText('“Help” always opens https://shop.example/')).toBeInTheDocument();
    expect(screen.getByText('Keep it shorter')).toBeInTheDocument();
    expect(screen.queryByText(/^To count who presses/)).toBeNull();
  });

  it('says how a button becomes countable, and shows nothing without buttons', async () => {
    const api = mockApi({ [`GET ${API}/whatsapp/templates`]: { buttonBase: base, items: [template({ links: [button(0, 'Help', { personal: false })] })] } });
    const view = renderPage(<Buttons />, { definition, session: owner });
    expect(await screen.findByText(`To count who presses a button, give it this address in the template: ${base}`)).toBeInTheDocument();
    view.unmount();
    api.set(`GET ${API}/whatsapp/templates`, { buttonBase: base, items: [template({})] });
    renderPage(<Buttons />, { definition, session: owner });
    await waitFor(() => expect(api.calls).toHaveLength(2));
    expect(screen.queryByRole('group', { name: 'Buttons' })).toBeNull();
  });
});

describe('What a WhatsApp campaign costs', () => {
  const C = `${API}/campaigns/c1/cost`;
  const cost: Cost = {
    messages: 1200, category: 'marketing', amount: 1090, unpriced: 3, sent: false,
    lines: [{ code: '91', price: 0.8631, messages: 1000, amount: 863.1 }, { code: '', price: 1, messages: 100, amount: 100 }, { code: 'own', price: 2, messages: 97, amount: 194 }],
  };

  it('shows the estimate with its prices', async () => {
    mockApi({ [`GET ${C}`]: cost });
    const view = renderPage(<CostCard campaign="c1" />, { definition, session: member });
    expect(await screen.findByText(`About ${formatMoney(1090)} for 1,200 marketing messages`)).toBeInTheDocument();
    expect(screen.getByText(/^Country code 91: 1000 × .*0\.8631 = /)).toBeInTheDocument();
    expect(screen.getByText(/^Every other country: /)).toBeInTheDocument();
    expect(screen.getByText(/^Your own price: /)).toBeInTheDocument();
    expect(screen.getByText(/^No price is known for 3 messages, so the amount leaves them out\./)).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
    view.unmount();
    mockApi({ [`GET ${C}`]: { ...cost, messages: 1, category: 'service', sent: true, unpriced: 1, lines: [], amount: 0 } });
    renderPage(<CostCard campaign="c1" />, { definition, session: member });
    expect(await screen.findByText(`${formatMoney(0)} for 1 service message sent`)).toBeInTheDocument();
    expect(screen.getByText(/leaves it out\./)).toBeInTheDocument();
  });

  it('takes a price of your own', async () => {
    const P = `${API}/whatsapp/price`;
    const api = mockApi({ [`GET ${C}`]: { ...cost, unpriced: 0 }, [`GET ${P}`]: { price: null, known: 0 }, [`PUT ${P}`]: { status: 422, body: { error: 'Check the form', fields: { price: 'Enter a price from 0 to 10,000' } } } });
    renderPage(<CostCard campaign="c1" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Set your own price' }));
    const dialog = screen.getByRole('dialog');
    const box = within(dialog).getByLabelText(/^Price of one message/);
    await waitFor(() => expect(api.to(`GET ${P}`)).toHaveLength(1));
    await userEvent.type(box, '-1');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save price' }));
    expect(await within(dialog).findByText('Enter a price from 0 to 10,000')).toBeInTheDocument();
    expect(api.to(`PUT ${P}`)).toHaveLength(0);
    await userEvent.clear(box);
    await userEvent.type(box, '4');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save price' }));
    await waitFor(() => expect(api.to(`PUT ${P}`)).toHaveLength(1));
    api.set(`PUT ${P}`, { status: 422, body: { error: 'Not saved', fields: { other: 'x' } } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save price' }));
    expect(await within(dialog).findByText('Leave it empty when you do not know it.')).toBeInTheDocument();
    api.set(`PUT ${P}`, { price: null, known: 0 });
    await userEvent.clear(box);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save price' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`PUT ${P}`).map((c) => c.body)).toEqual([{ price: 4 }, { price: 4 }, { price: null }]);
    expect(api.to(`GET ${C}`)).toHaveLength(2);
    api.set(`GET ${P}`, { price: 2, known: 0 });
    await userEvent.click(screen.getByRole('button', { name: 'Set your own price' }));
    await waitFor(() => expect(screen.getByLabelText(/^Price of one message/)).toHaveValue(2));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});

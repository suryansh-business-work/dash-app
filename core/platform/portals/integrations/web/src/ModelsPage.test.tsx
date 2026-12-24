import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { ModelsPage } from './ModelsPage.tsx';
import type { AiCatalogue, CatalogueModel } from './types.ts';

const PAGE = 'GET /api/o/acme/ai-models';
const SYNC = 'POST /api/o/acme/ai-models/sync';

const model = (m: Partial<CatalogueModel> & Pick<CatalogueModel, 'id' | 'name'>): CatalogueModel => ({
  model: m.id, provider: 'Anthropic', connection: 'c1', connectionName: 'Main AI', kind: 'text', status: 'available', warning: '', dear: false, priceIn: 3, priceOut: 15,
  priceSource: 'list', ends: null, replacement: null, contextTokens: 200000, vision: true, reasoning: false, ownPriceIn: null, ownPriceOut: null, ownEnds: null, ...m,
});
const page: AiCatalogue = {
  models: [
    model({ id: 'm1', name: 'Small' }),
    model({ id: 'm2', name: 'Grand', warning: 'Dear: $75 for a million tokens of answer.', dear: true, priceOut: 75, ownPriceOut: 75, priceSource: 'own' }),
    model({ id: 'm3', name: 'Old', status: 'ending', warning: 'Will be switched off on 2027-02-01.', ends: '2027-02-01', replacement: 'Small' }),
    model({ id: 'm4', name: 'Painter', kind: 'image', priceIn: null, priceOut: null, priceSource: null }),
  ],
  connections: [
    { id: 'c1', name: 'Main AI', provider: 'Anthropic', model: 'm1', isDefault: true, active: true, status: 'connected', at: '2026-12-18T10:00:00Z', count: 4, error: '' },
    { id: 'c2', name: 'Spare', provider: 'Groq', model: '', isDefault: false, active: true, status: 'error', at: null, count: 0, error: '401 Invalid key' },
    { id: 'c3', name: 'New', provider: 'Mistral', model: '', isDefault: false, active: true, status: 'connected', at: null, count: 0, error: '' },
  ],
  limits: { dearInput: null, dearOutput: 25, warnDays: 90 },
  defaults: [
    { task: 'chat', kind: 'text', name: 'Chat and writing', help: 'Everything else.', connection: '', model: '', features: [], warning: '' },
    { task: 'quick', kind: 'text', name: 'Short and cheap', help: 'Labels.', connection: '', model: '', features: [], warning: '' },
    { task: 'reasoning', kind: 'text', name: 'Hard thinking', help: 'Plans.', connection: 'c1', model: 'm3', features: ['crm.score.*'], warning: 'Will be switched off on 2027-02-01.' },
    { task: 'image', kind: 'image', name: 'Pictures', help: 'From a description.', connection: '', model: '', features: [], warning: '' },
  ],
  canManage: true,
};
const show = () => renderPage(<ModelsPage title="AI models" />);
const dialog = () => within(screen.getByRole('dialog'));
const table = () => screen.findByRole('table', { name: 'AI models' });

describe('AI models', () => {
  it('shows prices, ends, warnings and which model answers what', async () => {
    mockApi({ [PAGE]: page });
    show();
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    const rows = within(await table());
    expect(rows.getByText('Will be switched off on 2027-02-01. Its successor is Small.')).toBeInTheDocument();
    expect(rows.getByText('Ends soon')).toBeInTheDocument();
    expect(rows.getByText('$75')).toBeInTheDocument();
    expect(rows.getAllByText('—').length).toBeGreaterThan(0);
    const what = within(screen.getByRole('region', { name: 'Which model answers what' }));
    expect(what.getByText('The model of the default AI connection')).toBeInTheDocument();
    expect(what.getByText('The same as chat and writing')).toBeInTheDocument();
    expect(what.getByText('Old')).toBeInTheDocument();
    expect(what.getByText('crm.score.*')).toBeInTheDocument();
    expect(screen.getByText(/Main AI \(Anthropic\): 4 models, read/)).toBeInTheDocument();
    expect(screen.getByText('Spare (Groq): 401 Invalid key')).toBeInTheDocument();
    expect(screen.getByText('New (Mistral): not read yet')).toBeInTheDocument();
    expect(screen.getByText(/Dear from \$25 out: 1 models\. Warned 90 days before an end, the next on/)).toBeInTheDocument();
  });

  it('writes an own price, and refuses what is no number', async () => {
    const api = mockApi({ [PAGE]: page, 'PUT /api/o/acme/ai-models/m1/price': page, 'PUT /api/o/acme/ai-models/m2/price': page });
    show();
    await userEvent.click(within(await table()).getByText('Small'));
    expect(dialog().getByText(/\$3 in and \$15 out, from the public price list/)).toBeInTheDocument();
    const [input, output] = [dialog().getByLabelText('Dollars for a million tokens in'), dialog().getByLabelText('Dollars for a million tokens out')];
    await userEvent.type(input, 'x');
    await userEvent.type(output, '-1');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await dialog().findAllByText('A number, 0 or more.')).toHaveLength(2);
    expect(api.to('PUT /api/o/acme/ai-models/m1/price')).toHaveLength(0);
    await userEvent.clear(input);
    await userEvent.clear(output);
    await userEvent.type(output, '12.5');
    await userEvent.type(dialog().getByLabelText('Switched off on'), '2027-05-31');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The price of Small is saved.')).toBeInTheDocument();
    expect(api.to('PUT /api/o/acme/ai-models/m1/price')[0]?.body).toEqual({ input: null, output: 12.5, ends: '2027-05-31' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(await table()).getByText('Grand'));
    await userEvent.clear(dialog().getByLabelText('Dollars for a million tokens out'));
    await userEvent.type(dialog().getByLabelText('Dollars for a million tokens in'), '2');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to('PUT /api/o/acme/ai-models/m2/price')[0]?.body).toEqual({ input: 2, output: null, ends: '' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(await table()).getByText('Painter'));
    expect(dialog().getByText(/no price is known/)).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('sets when to warn', async () => {
    const api = mockApi({ [PAGE]: { ...page, limits: { dearInput: 5, dearOutput: null, warnDays: 30 }, models: page.models.slice(0, 1) }, 'PUT /api/o/acme/ai-model-limits': page });
    show();
    expect(await screen.findByText(/Dear from \$5 in: 0 models\. Warned 30 days before an end\./)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Warnings' }));
    const days = dialog().getByLabelText('Days before a model ends');
    const [input, output] = [dialog().getByLabelText(/for a million tokens in$/), dialog().getByLabelText(/for a million tokens out$/)];
    await userEvent.clear(days);
    await userEvent.type(days, '0');
    await userEvent.clear(input);
    await userEvent.type(input, 'a');
    await userEvent.type(output, 'b');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await dialog().findAllByText('A number, 0 or more.')).toHaveLength(2);
    expect(dialog().getByText('A whole number from 1 to 365.')).toBeInTheDocument();
    expect(api.to('PUT /api/o/acme/ai-model-limits')).toHaveLength(0);
    await userEvent.clear(days);
    await userEvent.type(days, '60');
    await userEvent.clear(input);
    await userEvent.clear(output);
    await userEvent.type(output, '40');
    api.set(PAGE, { ...page, limits: { dearInput: null, dearOutput: null, warnDays: 60 } });
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The warnings are saved.')).toBeInTheDocument();
    expect(api.to('PUT /api/o/acme/ai-model-limits')[0]?.body).toEqual({ dearInput: null, dearOutput: 40, warnDays: 60 });
    expect(await screen.findByText(/Dear from no price on/)).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Warnings' }));
    await userEvent.type(dialog().getByLabelText(/for a million tokens in$/), '4');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to('PUT /api/o/acme/ai-model-limits')[1]?.body).toEqual({ dearInput: 4, dearOutput: null, warnDays: 60 }));
  });

  it('chooses the model of a kind of question', async () => {
    const SET = 'PUT /api/o/acme/ai-defaults';
    const api = mockApi({ [PAGE]: page, [SET]: page });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Choose the model: Hard thinking' }));
    expect(dialog().getByLabelText('Model')).toHaveValue('Old · Main AI');
    expect(dialog().getByText('Will be switched off on 2027-02-01.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Open' }));
    expect(screen.queryByRole('option', { name: /Painter/ })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('option', { name: 'Grand · Main AI' }));
    await userEvent.type(dialog().getByLabelText('AI features of this kind'), ', hr.plan');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Grand answers now. Dear: $75 for a million tokens of answer.')).toBeInTheDocument();
    expect(api.to(SET)[0]?.body).toEqual({ task: 'reasoning', connection: 'c1', model: 'm2', features: ['crm.score.*', ' hr.plan'] });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Choose the model: Chat and writing' }));
    expect(dialog().getByText(/default AI connection answers/)).toBeInTheDocument();
    expect(dialog().queryByLabelText('AI features of this kind')).not.toBeInTheDocument();
    api.set(SET, { status: 400, body: { error: 'The connection has no such model.' } });
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await dialog().findByText('The connection has no such model.')).toBeInTheDocument();
    api.set(SET, page);
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Chat and writing has no model of its own now.')).toBeInTheDocument();
    expect(api.to(SET)[2]?.body).toEqual({ task: 'chat', connection: '', model: '' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Choose the model: Short and cheap' }));
    expect(dialog().getByText(/model for chat and writing answers/)).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // Pictures are made by a model that makes pictures.
    expect(screen.getByText('The first connection that can')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Choose the model: Pictures' }));
    expect(dialog().getByText('Blank: the first connection that can does it.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Open' }));
    expect(screen.queryByRole('option', { name: /Grand/ })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('option', { name: 'Painter · Main AI' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Pictures: Painter does it now.')).toBeInTheDocument();
    expect(api.to(SET).at(-1)?.body).toEqual({ task: 'image', connection: 'c1', model: 'm4' });
  });

  it('reads the models now and says what went wrong', async () => {
    const api = mockApi({ [PAGE]: page, [SYNC]: { results: [{ name: 'Main AI', count: 4, busy: false }] } });
    const { unmount } = show();
    const read = async () => userEvent.click(await screen.findByRole('button', { name: 'Read models now' }));
    await read();
    expect(await screen.findByText('The models were read.')).toBeInTheDocument();
    unmount();
    show();
    api.set(SYNC, { results: [{ name: 'Main AI', count: null, busy: true }] });
    await read();
    expect(await screen.findByText('The models are being read already.')).toBeInTheDocument();
    api.set(SYNC, { results: [{ name: 'Spare', error: '401 Invalid key' }] });
    await read();
    const said = await screen.findByText('Spare: 401 Invalid key');
    await userEvent.click(within(said.closest<HTMLElement>('.MuiAlert-root')!).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('Spare: 401 Invalid key')).not.toBeInTheDocument();
    api.set(SYNC, { status: 429, body: { error: 'Too many tests.' } });
    await read();
    expect(await screen.findByText('Too many tests.')).toBeInTheDocument();
  });

  it('lets members only look, and says when there is nothing', async () => {
    const api = mockApi({ [PAGE]: { ...page, canManage: false, defaults: [{ ...page.defaults[0]!, model: 'unknown-model', connection: 'c9' }] } });
    const { unmount } = show();
    expect(await screen.findByText('unknown-model')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Read models now' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Choose the model/ })).not.toBeInTheDocument();
    unmount();
    api.set(PAGE, { ...page, models: [], connections: [] });
    const empty = show();
    expect(await screen.findByText(/No AI provider is connected yet/)).toBeInTheDocument();
    empty.unmount();
    api.set(PAGE, { status: 500, body: { error: 'Try later.' } });
    show();
    expect(await screen.findByText('Try later.')).toBeInTheDocument();
  });
});

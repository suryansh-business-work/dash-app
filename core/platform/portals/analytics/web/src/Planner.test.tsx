import { formatValue } from '@dashapp/platform-ui';
import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, show, toast } from './fixtures.ts';
import { formatUnit, thisMonth } from './format.ts';
import { PlanCharts } from './PlanCharts.tsx';
import { Planner } from './Planner.tsx';
import type { Calculated, Plan, PlannerModel } from './teamApi.ts';

const P = `${API}/planner`;
const leads: PlannerModel = {
  id: 'leads', version: 0, ready: true, mayChange: false, name: 'Leads to revenue', description: 'How many leads a revenue needs.',
  inputs: [{ key: 'revenue', label: 'Revenue to reach', unit: 'money', value: 1000, hint: 'In a month.' }, { key: 'win_rate', label: 'Good leads that buy', unit: 'percent', value: 20, hint: '' }],
  results: [{ key: 'customers', label: 'Customers needed', unit: 'number', formula: 'ceil(revenue / 100)', note: 'At 100 each', main: true }], charts: [],
};
const own: PlannerModel = {
  ...leads, id: 'm1', version: 4, ready: false, mayChange: true, name: 'Our shop', description: '',
  charts: [{ title: 'A year', kind: 'year', of: ['revenue'], start: 'customers' }, { title: 'Both', kind: 'compare', of: ['revenue'], start: '' }],
};
const calculated = (over: Partial<Calculated> = {}): Calculated => ({
  results: [
    { key: 'customers', label: 'Customers needed', unit: 'number', note: 'At 100 each', main: true, value: 10, formula: 'round up(Revenue to reach ÷ 100)' },
    { key: 'rate', label: 'Margin', unit: 'percent', note: '', main: true, value: null, formula: 'Left ÷ Revenue' },
    { key: 'left', label: 'Left', unit: 'money', note: '', main: false, value: 400, formula: 'Revenue − Costs' },
  ],
  charts: [], ...over,
});
const plan: Plan = {
  ...calculated(), id: 'p1', version: 3, name: 'Second half', notes: 'With two people more', currency: 'EUR', modelId: 'leads', modelName: 'Leads to revenue', madeBy: 'max@acme.com', createdAt: '2026-11-01T10:00:00Z',
  updatedAt: '2026-11-02T10:00:00Z', updatedBy: 'asha@acme.com', mayChange: true, model: leads, values: { revenue: 5000 },
};
const models = { models: [leads, own], mayAdd: true };
const answers = { [`GET ${P}/models`]: models, [`POST ${P}/calculate`]: calculated(), [`GET ${P}/plans`]: { plans: [{ ...plan, main: plan.results.slice(0, 1) }] }, [`GET ${P}/plans/p1`]: plan };
const page = () => show(<Planner title="Growth planner" />);
const tab = async (name: string) => userEvent.click(screen.getByRole('tab', { name }));
const press = async (name: string) => userEvent.click(await screen.findByRole('button', { name }));
const rewrite = async (field: HTMLElement, text: string) => {
  await userEvent.clear(field);
  if (text) await userEvent.type(field, text);
};
const openPlan = async () => {
  await tab('Saved plans');
  await userEvent.click(await screen.findByText('Second half'));
  await screen.findByRole('heading', { name: 'Second half' });
};

describe('figures of the planner', () => {
  it('write money only with a currency, and percentages as they are', () => {
    expect([formatUnit(20, 'percent', ''), formatUnit(1500, 'money', ''), formatUnit(1500, 'money', 'EUR'), formatUnit(null, 'number', '')]).toEqual(['20%', formatValue(1500, 'number'), formatValue(1500, 'currency', 'EUR'), '—']);
    expect(thisMonth(new Date(2026, 2, 5))).toBe('2026-03');
  });
});

describe('PlanCharts', () => {
  const twelve = (by: number) => Array.from({ length: 12 }, (_, i) => by * (i + 1));

  it('draws a year with what comes of it in words, and as a table', async () => {
    show(<PlanCharts currency="EUR" charts={[{ title: 'Twelve months', kind: 'year', unit: 'money', lines: [{ key: 'in', label: 'Earned', points: twelve(100) }, { key: 'out', label: 'Balance', points: twelve(-10) }, { key: 'no', label: 'Unknown', points: Array(12).fill(null) }] }]} />);
    const euro = (n: number) => formatValue(n, 'currency', 'EUR');
    expect(screen.getByRole('img', { name: `Twelve months. After 12 months: Earned ${euro(1200)}, Balance ${euro(-120)}, Unknown —.` })).toBeInTheDocument();
    expect(document.querySelectorAll('polyline')).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: 'Twelve months: show the table' }));
    expect(screen.getAllByRole('row')).toHaveLength(13);
    expect(screen.getByRole('row', { name: `2 ${euro(200)} ${euro(-20)} —` })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Twelve months: show the chart' }));
    expect(screen.getByRole('img')).toBeInTheDocument();
  });

  it('draws a flat year, and figures side by side with their names', () => {
    show(<PlanCharts currency="" charts={[
      { title: 'Nothing', kind: 'year', unit: 'number', lines: [{ key: 'a', label: 'A', points: Array(12).fill(0) }] },
      { title: 'Side by side', kind: 'compare', unit: 'number', lines: [{ key: 'b', label: 'Up', points: [50] }, { key: 'c', label: 'Down', points: [-25] }, { key: 'd', label: 'None', points: [null] }] },
      { title: 'All zero', kind: 'compare', unit: 'number', lines: [{ key: 'e', label: 'Zero', points: [0] }] },
    ]} />);
    expect(document.querySelector('polyline')!.getAttribute('points')).not.toContain('NaN');
    expect(screen.getByText('Down').nextSibling).toHaveTextContent(formatValue(-25, 'number'));
    expect(screen.getByText('None').nextSibling).toHaveTextContent('—');
    expect(screen.getByText('Zero')).toBeInTheDocument();
  });
});

describe('Calculator', () => {
  it('calculates on the server what is typed, with each formula in words', async () => {
    const api = mockApi(answers);
    page();
    expect(await screen.findByRole('row', { name: /Customers needed.*round up/ })).toBeInTheDocument();
    expect(api.to(`POST ${P}/calculate`)[0]!.body).toEqual({ modelId: 'leads', values: { revenue: 1000, win_rate: 20 } });
    expect(screen.getByText('Cannot be calculated from these figures.')).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    const revenue = screen.getByLabelText('Revenue to reach (money)');
    await rewrite(revenue, '');
    expect(await screen.findByText('Fill in every figure to calculate.')).toBeInTheDocument();
    await userEvent.type(revenue, '2500');
    await waitFor(() => expect(api.to(`POST ${P}/calculate`).at(-1)!.body).toEqual({ modelId: 'leads', values: { revenue: 2500, win_rate: 20 } }));
    api.set(`POST ${P}/calculate`, { status: 422, body: { error: 'This number is too large.' } });
    await userEvent.type(revenue, '0');
    expect(await screen.findByText('This number is too large.')).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /Customers needed/ })).toBeInTheDocument();
  });

  it('drops an answer that comes after a newer one', async () => {
    let late: (answer: Calculated) => void = () => undefined;
    const api = mockApi({ ...answers, [`POST ${P}/calculate`]: () => new Promise<Calculated>((done) => { late = done; }) });
    page();
    await waitFor(() => expect(api.to(`POST ${P}/calculate`)).toHaveLength(1));
    api.set(`POST ${P}/calculate`, calculated());
    await userEvent.type(screen.getByLabelText('Revenue to reach (money)'), '0');
    const row = await screen.findByRole('row', { name: /Customers needed At 100 each 10/ });
    late(calculated({ results: [] }));
    await new Promise((r) => { setTimeout(r, 50); });
    expect(row).toBeInTheDocument();
  });

  it('saves the figures as a plan and opens it', async () => {
    const api = mockApi({ ...answers, [`POST ${P}/plans`]: plan });
    page();
    await userEvent.click(await screen.findByRole('combobox', { name: 'Model' }));
    await userEvent.click(screen.getByRole('option', { name: 'Our shop' }));
    const revenue = screen.getByLabelText('Revenue to reach (money)');
    await rewrite(revenue, '');
    await press('Save plan');
    expect(await screen.findByText('Enter a number')).toBeInTheDocument();
    await userEvent.type(revenue, '5000');
    await press('Save plan');
    const dialog = await screen.findByRole('dialog', { name: 'Save plan' });
    const currency = within(dialog).getByLabelText('Currency');
    expect(currency).toHaveValue('INR');
    await rewrite(currency, 'e');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save plan' }));
    expect(await within(dialog).findByText('Give the plan a name')).toBeInTheDocument();
    expect(within(dialog).getByText('Use three letters, like EUR')).toBeInTheDocument();
    await rewrite(currency, 'eur');
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Second half');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save plan' }));
    await toast('Plan saved.');
    expect(api.to(`POST ${P}/plans`)[0]!.body).toEqual({ name: 'Second half', notes: '', currency: 'EUR', modelId: 'm1', values: { revenue: 5000, win_rate: 20 } });
    expect(await screen.findByRole('heading', { name: 'Second half' })).toBeInTheDocument();
    expect(screen.getByText('With two people more')).toBeInTheDocument();
  });

  it('changes a plan, copies it and leaves it for a new one', async () => {
    const api = mockApi({ ...answers, [`PUT ${P}/plans/p1`]: plan, [`POST ${P}/plans`]: { ...plan, id: 'p2', name: 'Copy' }, [`GET ${P}/plans/p2`]: { ...plan, id: 'p2', name: 'Copy of it', notes: '', mayChange: false } });
    page();
    await openPlan();
    await waitFor(() => expect(api.to(`POST ${P}/calculate`).at(-1)?.body).toEqual({ planId: 'p1', values: { revenue: 5000, win_rate: 20 } }));
    await press('Save changes');
    const change = await screen.findByRole('dialog', { name: 'Save changes' });
    expect(within(change).getByLabelText('Name')).toHaveValue('Second half');
    await userEvent.click(within(change).getByRole('button', { name: 'Save changes' }));
    await toast('Plan saved.');
    expect(api.to(`PUT ${P}/plans/p1`)[0]!.body).toEqual({ name: 'Second half', notes: 'With two people more', currency: 'EUR', version: 3, values: { revenue: 5000, win_rate: 20 } });
    await press('Save a copy');
    const copy = await screen.findByRole('dialog', { name: 'Save a copy' });
    expect(within(copy).getByLabelText('Name')).toHaveValue('Copy of Second half');
    await userEvent.click(within(copy).getByRole('button', { name: 'Save a copy' }));
    await toast('Plan saved.');
    expect(api.to(`POST ${P}/plans`)[0]!.body).toMatchObject({ planId: 'p1', name: 'Copy of Second half' });
    // Somebody else's plan can only be copied.
    expect(await screen.findByRole('heading', { name: 'Copy of it' })).toBeInTheDocument();
    for (const name of ['Save changes', 'Delete plan']) expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
    await press('New plan');
    expect(await screen.findByRole('button', { name: 'Save plan' })).toBeInTheDocument();
  });

  it('deletes a plan after a question', async () => {
    const api = mockApi({ ...answers, [`DELETE ${P}/plans/p1`]: { status: 500, body: { error: 'Try again.' } } });
    page();
    await openPlan();
    const answer = async (name: string) => {
      await press('Delete plan');
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this plan?' })).getByRole('button', { name }));
    };
    await answer('Cancel');
    expect(api.to(`DELETE ${P}/plans/p1`)).toHaveLength(0);
    await answer('Delete');
    await toast('Try again.');
    api.set(`DELETE ${P}/plans/p1`, { deleted: true });
    api.set(`GET ${P}/plans`, { plans: [] });
    await answer('Delete');
    await toast('Plan deleted.');
    expect(await screen.findByText(/No saved plans yet/)).toBeInTheDocument();
  });
});

describe('Models', () => {
  it('uses a model, and deletes one of our own after a question', async () => {
    const api = mockApi({ ...answers, [`DELETE ${P}/models/m1`]: { status: 500, body: { error: 'Try again.' } } });
    page();
    await tab('Models');
    expect(await screen.findByText('Comes ready')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Change Leads to revenue' })).not.toBeInTheDocument();
    const answer = async (name: string) => {
      await press('Delete Our shop');
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this model?' })).getByRole('button', { name }));
    };
    await answer('Cancel');
    await answer('Delete');
    await toast('Try again.');
    api.set(`DELETE ${P}/models/m1`, { deleted: true });
    await answer('Delete');
    await toast('Model deleted.');
    expect(api.to(`DELETE ${P}/models/m1`)).toHaveLength(2);
    await press('Use Our shop');
    expect(await screen.findByRole('combobox', { name: 'Model' })).toHaveTextContent('Our shop');
  });

  it('writes a new model, checked first', async () => {
    const api = mockApi({ ...answers, [`POST ${P}/models`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { 'results.0.formula': '"x" is no input and no result above this one.' } } } });
    page();
    await tab('Models');
    await press('New model');
    const dialog = await screen.findByRole('dialog', { name: 'New model' });
    const save = () => userEvent.click(within(dialog).getByRole('button', { name: 'Save model' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add an input' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Remove Input 2' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add a result' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Remove Result 2' }));
    await save();
    expect(await within(dialog).findByText('Write how it is calculated')).toBeInTheDocument();
    await userEvent.type(within(dialog).getAllByLabelText('Name')[0]!, 'Workshops');
    const [first, second] = [within(dialog).getByRole('group', { name: 'Input 1' }), within(dialog).getByRole('group', { name: 'Result 1' })];
    await userEvent.type(within(first).getByLabelText('Label'), 'Seats');
    await userEvent.type(within(first).getByLabelText('Name in formulas'), 'Seats!');
    await userEvent.type(within(second).getByLabelText('Label'), 'Sold');
    await userEvent.type(within(second).getByLabelText('Name in formulas'), 'sold');
    await userEvent.type(within(second).getByLabelText('Formula'), 'x * 2');
    expect(within(dialog).getByText('Start with a small letter, then small letters, digits and _')).toBeInTheDocument();
    await rewrite(within(first).getByLabelText('Name in formulas'), 'seats');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Charts' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add a chart' }));
    const chart = within(dialog).getByRole('group', { name: 'Chart 1' });
    await userEvent.type(within(chart).getByLabelText('Title'), 'A year');
    await save();
    expect(await within(chart).findByText('Choose at least one')).toBeInTheDocument();
    await userEvent.click(within(chart).getByLabelText('Shows'));
    await userEvent.click(screen.getByRole('option', { name: 'A year, added up by month' }));
    await userEvent.click(within(chart).getByLabelText('Figures'));
    await userEvent.click(await screen.findByRole('option', { name: 'Seats' }));
    expect(within(chart).getByLabelText('Starts from')).toBeInTheDocument();
    await save();
    expect(await within(dialog).findByText('"x" is no input and no result above this one.')).toBeInTheDocument();
    api.set(`POST ${P}/models`, own);
    await save();
    await toast('Model saved.');
    expect(api.to(`POST ${P}/models`).at(-1)!.body).toEqual({
      version: 0,
      model: {
        name: 'Workshops', description: '', inputs: [{ key: 'seats', label: 'Seats', unit: 'number', value: 0, hint: '' }],
        results: [{ key: 'sold', label: 'Sold', unit: 'number', formula: 'x * 2', note: '', main: true }], charts: [{ title: 'A year', kind: 'year', of: ['seats'], start: '' }],
      },
    });
  }, 20_000);

  it('changes our own model and copies a ready one', async () => {
    const api = mockApi({ ...answers, [`PUT ${P}/models/m1`]: own, [`POST ${P}/models`]: own });
    page();
    await tab('Models');
    await press('Change Our shop');
    const dialog = await screen.findByRole('dialog', { name: 'Change Our shop' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save model' }));
    await toast('Model saved.');
    const { id: _, version: __, ready: ___, mayChange: ____, ...body } = own;
    expect(api.to(`PUT ${P}/models/m1`)[0]!.body).toEqual({ version: 4, model: body });
    await press('Copy Leads to revenue');
    const copy = await screen.findByRole('dialog', { name: 'New model' });
    expect(within(copy).getAllByLabelText('Name')[0]).toHaveValue('Copy of Leads to revenue');
    await userEvent.click(within(copy).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('lets members use models only', async () => {
    mockApi({ ...answers, [`GET ${P}/models`]: { models: [leads, { ...own, mayChange: false }], mayAdd: false } });
    page();
    await tab('Models');
    expect(await screen.findByRole('button', { name: 'Use Our shop' })).toBeInTheDocument();
    for (const name of ['New model', 'Copy Our shop', 'Change Our shop', 'Delete Our shop']) expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
  });
});

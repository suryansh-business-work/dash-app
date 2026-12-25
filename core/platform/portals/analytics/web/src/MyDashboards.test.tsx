import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { draftOf, EMPTY } from './DashboardForm.tsx';
import { admin, API, catalog, definition, M, member, opened, reading, saved, savedFiles, show, toast, widgetReading, window2 } from './fixtures.ts';
import { aboutDashboard, MyDashboards } from './MyDashboards.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const LIST = `${API}/dashboards`;
const ONE = `${LIST}/d1`;
const template = { key: 'sales', name: 'Sales starter', description: 'Leads and deals', widgets: saved().widgets };
const openOne = (session = admin) => renderPage(<MyDashboards title="Dashboards" />, { definition, session, path: '/o/acme/dashboards?id=d1' });
const answerYes = async (name: string) => userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name }));
const choose = async (label: string, option: string) => {
  await userEvent.click(screen.getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('the list of dashboards', () => {
  it('says about each whose it is, who sees it and when it is mailed', () => {
    expect(aboutDashboard(saved(), 'asha@acme.com')).toBe('1 figure · only you');
    expect(aboutDashboard(saved({ widgets: [], sharing: 'people', people: ['a@x.com', 'b@x.com'] }), 'asha@acme.com')).toBe('0 figures · shared with 2');
    expect(aboutDashboard(saved({ sharing: 'team', mail: { every: 'weekly', recipients: ['a@x.com'], summary: false } }), 'asha@acme.com')).toBe('1 figure · open to everyone · mailed every week');
    expect(aboutDashboard(saved({ sharing: 'team' }), 'max@acme.com')).toBe('1 figure · by asha@acme.com');
  });

  it('makes one from a ready-made dashboard and opens it', async () => {
    const api = mockApi({ [`GET ${LIST}`]: { dashboards: [], templates: [template] }, [`POST ${LIST}`]: { status: 201, body: saved() }, [`GET ${ONE}/data`]: opened() });
    show(<MyDashboards title="Dashboards" />);
    expect(await screen.findByText(/No dashboards yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Use it: Sales starter' }));
    expect(await screen.findByRole('heading', { name: 'Deals won' })).toBeInTheDocument();
    expect(api.to(`POST ${LIST}`)[0]!.body).toEqual({ ...EMPTY, name: 'Sales starter', description: 'Leads and deals', widgets: template.widgets });
    await userEvent.click(screen.getByRole('button', { name: 'All dashboards' }));
    expect(await screen.findByText(/No dashboards yet/)).toBeInTheDocument();
  });

  it('copies one as the own private one, and says when that fails', async () => {
    const shared = saved({ owner: 'max@acme.com', mayEdit: false, sharing: 'people', people: ['asha@acme.com'], mail: { every: 'daily', recipients: ['x@acme.com'], summary: true } });
    const api = mockApi({ [`GET ${LIST}`]: { dashboards: [shared], templates: [] }, [`POST ${LIST}`]: { status: 409, body: { error: 'There are too many dashboards' } } });
    show(<MyDashboards title="Dashboards" />);
    const card = await screen.findByRole('article', { name: 'Sales' });
    expect(within(card).queryByRole('button', { name: 'Delete Sales' })).not.toBeInTheDocument();
    await userEvent.click(within(card).getByRole('button', { name: 'Copy Sales' }));
    expect(await screen.findByText('There are too many dashboards')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}`)[0]!.body).toEqual({ ...draftOf(saved()), name: 'Copy of Sales', mail: EMPTY.mail });
  });

  it('deletes one after asking', async () => {
    const api = mockApi({ [`GET ${LIST}`]: { dashboards: [saved({ description: '' })], templates: [] }, [`DELETE ${ONE}`]: { id: 'd1' } });
    show(<MyDashboards title="Dashboards" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Sales' }));
    await answerYes('Cancel');
    expect(api.to(`DELETE ${ONE}`)).toHaveLength(0);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Sales' }));
    await answerYes('Delete');
    expect(await screen.findByText('Sales is deleted.')).toBeInTheDocument();
    expect(api.to(`GET ${LIST}`)).toHaveLength(2);
  });

  it('opens one, and starts an empty one', async () => {
    const api = mockApi({ [`GET ${LIST}`]: { dashboards: [saved()], templates: [] }, [`GET ${ONE}/data`]: opened({ widgets: [], dashboard: saved({ widgets: [] }) }), [`POST ${LIST}`]: { status: 201, body: saved() } });
    show(<MyDashboards title="Dashboards" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Open Sales' }));
    expect(await screen.findByText('This dashboard is empty. Add the first figure.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All dashboards' }));
    await userEvent.click(await screen.findByRole('button', { name: 'New dashboard' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'New dashboard' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Give it a name')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/^Name/), 'Mine');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('This dashboard is empty. Add the first figure.')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}`)[0]!.body).toEqual({ ...EMPTY, name: 'Mine' });
  });
});

describe('an open dashboard', () => {
  it('reads its own period first, then the one chosen', async () => {
    const api = mockApi({ [`GET ${ONE}/data`]: opened({ dashboard: saved({ days: 45, compare: 'year' }) }) });
    openOne();
    expect(await screen.findByRole('heading', { name: 'Deals won' })).toBeInTheDocument();
    expect(api.calls[0]!.query.has('days')).toBe(false);
    expect(screen.getByLabelText('Period')).toHaveTextContent('Last 45 days');
    await choose('Compare with', 'The period before');
    await waitFor(() => expect(api.to(`GET ${ONE}/data`)).toHaveLength(2));
    const { query } = api.to(`GET ${ONE}/data`)[1]!;
    expect([query.get('days'), query.get('compare')]).toEqual(['45', 'previous']);
  });

  it('says why it does not open, and leads back', async () => {
    mockApi({ [`GET ${ONE}/data`]: { status: 404, body: { error: 'There is no such dashboard.' } }, [`GET ${LIST}`]: { dashboards: [], templates: [] } });
    openOne();
    expect(await screen.findByText('There is no such dashboard.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All dashboards' }));
    expect(await screen.findByText(/No dashboards yet/)).toBeInTheDocument();
  });

  it('shows a member who may not change it only what they can do', async () => {
    const hidden = widgetReading({ id: 'x', title: 'Not for you to see', state: 'hidden', metric: null, value: null });
    const mailed = saved({ mayEdit: false, mail: { every: 'weekly', recipients: ['a@x.com'], summary: false } });
    const api = mockApi({ [`GET ${ONE}/data`]: opened({ dashboard: mailed, widgets: [widgetReading(), hidden] }) });
    openOne(member);
    expect(await screen.findByText(/a portal that is not open to you/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Behind it: Deals won' })).toBeInTheDocument();
    for (const name of ['Add a figure', 'Share and settings', 'Mail it now', 'Export', 'Change Deals won', 'Take off Deals won', 'Behind it: Not for you to see']) {
      expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
    }
    api.set(`GET ${ONE}/data`, opened({ dashboard: mailed, widgets: [] }));
    await choose('Period', 'Last 7 days');
    expect(await screen.findByText('There is nothing on this dashboard yet.')).toBeInTheDocument();
  });

  it('mails it now after asking', async () => {
    const mailed = saved({ description: '', mail: { every: '', recipients: ['a@x.com', 'b@x.com'], summary: false } });
    const api = mockApi({ [`GET ${ONE}/data`]: opened({ dashboard: mailed }), [`POST ${ONE}/send`]: { status: 201, body: { sent: 2 } } });
    openOne();
    const send = () => screen.findByRole('button', { name: 'Mail it now' });
    await userEvent.click(await send());
    expect(screen.getByText('It goes to a@x.com, b@x.com.')).toBeInTheDocument();
    await answerYes('Cancel');
    expect(api.to(`POST ${ONE}/send`)).toHaveLength(0);
    const answers = fetch;
    let arrive = () => {};
    vi.stubGlobal('fetch', async (...call: Parameters<typeof fetch>) => {
      await new Promise<void>((done) => { arrive = done; });
      return answers(...call);
    });
    await userEvent.click(await send());
    await answerYes('Send');
    expect(await screen.findByRole('button', { name: 'Sending…' })).toBeDisabled();
    vi.stubGlobal('fetch', answers);
    arrive();
    await toast('2 mails are on their way.');
    api.set(`POST ${ONE}/send`, { status: 201, body: { sent: 1 } });
    await userEvent.click(await send());
    await answerYes('Send');
    await toast('One mail is on its way.');
    api.set(`POST ${ONE}/send`, { status: 502, body: { error: 'No mail server' } });
    await userEvent.click(await send());
    await answerYes('Send');
    expect(await screen.findByText('No mail server')).toBeInTheDocument();
  });

  it('exports what it shows', async () => {
    const files = savedFiles();
    const api = mockApi({ [`GET ${ONE}/data`]: opened(), [`GET ${ONE}/export`]: 'Figure,Of' });
    openOne();
    await userEvent.click(await screen.findByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'CSV' }));
    await waitFor(() => expect(files).toHaveLength(1));
    expect(api.to(`GET ${ONE}/export`)[0]!.query.get('days')).toBe('30');
  });

  it('opens what is behind a figure, ready to be watched', async () => {
    const ready = widgetReading({ id: 'cash', title: 'Cash', chart: 'number', metric: { source: 'figures', figure: 'revenue-collected' } });
    const api = mockApi({ [`GET ${ONE}/data`]: opened({ widgets: [widgetReading(), ready] }), [`POST ${API}/metrics/behind`]: { window: window2, reading: reading(), splits: [] }, [`POST ${M}/alerts`]: { id: 'a1' } });
    openOne();
    for (const [name, watched] of [['Deals won', { tile: 'dashboard-figure', figure: 'd1/won' }], ['Cash', { tile: 'revenue-collected' }]] as const) {
      await userEvent.click(await screen.findByRole('button', { name: `Behind it: ${name}` }));
      await userEvent.click(screen.getByRole('button', { name: 'Watch it' }));
      await userEvent.type(screen.getByLabelText('Line'), '5');
      await userEvent.click(screen.getByRole('button', { name: 'Save alert' }));
      await toast(/Alert saved/);
      expect((api.to(`POST ${M}/alerts`).at(-1)!.body as { values: object }).values).toMatchObject(watched);
      await waitFor(() => expect(screen.queryByLabelText('Line')).not.toBeInTheDocument());
      await userEvent.click(screen.getByRole('button', { name: 'Close' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
  });
});

describe('sharing and settings', () => {
  it('shares with chosen people and has it mailed', async () => {
    const api = mockApi({
      [`GET ${ONE}/data`]: opened({ dashboard: saved({ days: 45 }) }),
      'GET /api/o/acme/staff': { items: [{ email: 'max@acme.com', name: 'Max', role: 'member' }, { email: 'asha@acme.com', name: 'Asha', role: 'admin' }] },
      [`PUT ${ONE}`]: { status: 422, body: { error: 'Check the fields', fields: { people: 'Choose who may see it.' } } },
    });
    openOne();
    await userEvent.click(await screen.findByRole('button', { name: 'Share and settings' }));
    await userEvent.type(screen.getByLabelText('Description'), '!');
    await choose('Opens with', 'Last 90 days');
    await choose('Compared with', 'The same time last year');
    await choose('Who can open it', 'People I choose');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Choose who may see it.')).toBeInTheDocument();
    for (const name of [/^Max/, /^Max/, /^Asha/]) {
      await userEvent.click(screen.getByLabelText('Add a person'));
      await userEvent.click(await screen.findByRole('option', { name }));
    }
    const chip = screen.getByText('asha@acme.com').closest<HTMLElement>('.MuiChip-root')!;
    await userEvent.click(within(chip).getByTestId('CancelIcon'));
    await choose('Mail it', 'Every week');
    await choose('Mail it', 'Not on a schedule');
    await choose('Mail it', 'Every month');
    await userEvent.type(screen.getByLabelText('Mailed to'), 'boss@acme.com; Max@acme.com');
    await userEvent.click(screen.getByLabelText('Start the mail with a few sentences by AI'));
    api.set(`PUT ${ONE}`, saved());
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${ONE}`).at(-1)!.body).toEqual({ version: 3, dashboard: {
      ...draftOf(saved()), description: 'What we sell!', days: 90, compare: 'year', sharing: 'people', people: ['max@acme.com'],
      mail: { every: 'monthly', recipients: ['boss@acme.com', 'max@acme.com'], summary: true },
    } });
  });

  it('keeps mailing to owners and admins, and loads what somebody else changed meanwhile', async () => {
    const api = mockApi({ [`GET ${ONE}/data`]: opened(), [`PUT ${ONE}`]: { status: 409, body: { error: 'This dashboard was changed a moment ago.' } } });
    openOne(member);
    await userEvent.click(await screen.findByRole('button', { name: 'Share and settings' }));
    expect(screen.queryByLabelText('Mail it')).not.toBeInTheDocument();
    api.set(`GET ${ONE}/data`, opened({ dashboard: saved({ version: 4 }) }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('This dashboard was changed a moment ago.')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`GET ${ONE}/data`)).toHaveLength(2));
    await act(async () => {});
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect((api.to(`PUT ${ONE}`).at(-1)!.body as { version: number }).version).toBe(4));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('the figures on it', () => {
  const start = (extra: Record<string, unknown> = {}) => mockApi({ [`GET ${ONE}/data`]: opened(), [`GET ${API}/metrics`]: catalog, [`PUT ${ONE}`]: saved(), ...extra });
  const last = (api: ReturnType<typeof mockApi>) => (api.to(`PUT ${ONE}`).at(-1)!.body as { dashboard: { widgets: unknown[] } }).dashboard.widgets;

  it('adds records of a portal, with a look at them first', async () => {
    const api = start({ [`POST ${API}/metrics/read`]: { window: window2, reading: reading({ value: 77, parts: [{ key: 'won', label: 'Won', value: 77, previous: 1 }] }) } });
    openOne();
    await userEvent.click(await screen.findByRole('button', { name: 'Add a figure' }));
    await userEvent.click(await screen.findByLabelText('Portal'));
    await userEvent.click(await screen.findByRole('option', { name: 'CRM' }));
    await choose('What to count', 'Deals');
    await choose('Which of them', 'Reached a value, like a stage');
    expect(screen.getByText(/or changed to it/)).toBeInTheDocument();
    await choose('Figure', 'Value');
    await choose('By', 'Region');
    expect(screen.queryByLabelText('Only')).not.toBeInTheDocument();
    await choose('By', 'Stage');
    await choose('Only', 'Won');
    await choose('Only', 'Every stage');
    await choose('Shown as', 'A list, largest first');
    // One value has no parts to list.
    await choose('Only', 'Won');
    expect(screen.getByLabelText('Shown as')).toHaveTextContent('A number');
    await choose('Only', 'Every stage');
    await userEvent.type(screen.getByLabelText('Title'), ' Stages ');
    await userEvent.click(screen.getByRole('button', { name: 'Show it' }));
    const look = await screen.findByRole('region', { name: 'Preview' });
    expect(within(look).getByRole('row', { name: 'Won 77 1 +76' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const metric = { source: 'records', portal: 'crm', module: 'deals', measure: 'reached', number: 'value', field: 'stage', value: '' };
    expect(last(api)).toEqual([...saved().widgets, { id: '', title: 'Stages', chart: 'list', metric }]);
  });

  it('leaves out of a figure what does not go with it', async () => {
    const two = [...saved().widgets, { ...saved().widgets[0]!, id: 'other' }];
    const api = start({ [`GET ${ONE}/data`]: opened({ dashboard: saved({ widgets: two }) }) });
    openOne();
    await userEvent.click(await screen.findByRole('button', { name: 'Change Deals won' }));
    await screen.findByLabelText('Portal');
    await choose('Which of them', 'Average of a number');
    expect(screen.queryByLabelText('By')).not.toBeInTheDocument();
    await choose('Figure', 'Value');
    await choose('Which of them', 'Deleted in the period');
    expect(screen.queryByLabelText('Figure')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${ONE}`)).toHaveLength(1));
    expect(last(api)).toEqual([{ id: 'won', title: 'Deals won', chart: 'line', metric: { source: 'records', portal: 'crm', module: 'deals', measure: 'deleted', number: '', field: '', value: '' } }, two[1]]);
  });

  it('adds an event, and a figure of the ready dashboards', async () => {
    const api = start({ [`GET ${API}/funnel-steps`]: { events: [{ step: 'event:sign_up', label: 'Sign up', count: 4 }], screens: [], elements: [], ready: [] } });
    openOne();
    await userEvent.click(await screen.findByRole('button', { name: 'Add a figure' }));
    await userEvent.click(await screen.findByLabelText('Count'));
    await userEvent.click(await screen.findByRole('option', { name: 'Events of our apps and websites' }));
    await userEvent.type(screen.getByLabelText('Event'), 'sign');
    await userEvent.click(await screen.findByRole('option', { name: 'sign_up' }));
    await choose('By', 'Platform');
    await userEvent.type(screen.getByLabelText('Only'), 'ios');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${ONE}`)).toHaveLength(1));
    expect(last(api)[1]).toEqual({ id: '', title: '', chart: 'number', metric: { source: 'events', event: 'sign_up', field: 'platform', value: 'ios' } });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Add a figure' }));
    await userEvent.click(await screen.findByLabelText('Count'));
    await userEvent.click(await screen.findByRole('option', { name: 'A figure of the ready dashboards' }));
    await choose('Figure', 'Revenue: collected');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${ONE}`)).toHaveLength(2));
    expect(last(api)[1]).toEqual({ id: '', title: '', chart: 'number', metric: { source: 'figures', figure: 'revenue-collected' } });
  });

  it('says what is wrong with one, and counts an event nobody sent yet', async () => {
    const api = start({ [`POST ${API}/metrics/read`]: { status: 400, body: { error: 'No events yet.' } }, [`PUT ${ONE}`]: { status: 422, body: { error: 'Check the fields', fields: { 'widgets.1': 'Choose a snake_case name.' } } } });
    openOne();
    await userEvent.click(await screen.findByRole('button', { name: 'Add a figure' }));
    await userEvent.click(await screen.findByLabelText('Count'));
    await userEvent.click(await screen.findByRole('option', { name: 'Events of our apps and websites' }));
    await userEvent.click(screen.getByRole('button', { name: 'Show it' }));
    expect(await screen.findByText('Choose an event.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Event'), 'Sign');
    await waitFor(() => expect(screen.queryByText('Choose an event.')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Show it' }));
    expect(await screen.findByText('No events yet.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Event'), ' Up');
    expect(screen.queryByText('No events yet.')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText(/Choose a snake_case name\./)).toBeInTheDocument();
    api.set(`POST ${API}/metrics/read`, { window: window2, reading: reading({ label: 'sign_up', value: 0, previous: 0 }) });
    await userEvent.click(screen.getByRole('button', { name: 'Show it' }));
    expect(await screen.findByRole('region', { name: 'Preview' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when no portal can be counted', async () => {
    start({ [`GET ${API}/metrics`]: { portals: [], figures: [], eventSplits: [] } });
    openOne();
    await userEvent.click(await screen.findByRole('button', { name: 'Add a figure' }));
    expect(await screen.findByText(/None of the portals you may open/)).toBeInTheDocument();
  });

  it('takes one off after asking', async () => {
    const api = start();
    openOne();
    const off = () => screen.findByRole('button', { name: 'Take off Deals won' });
    await userEvent.click(await off());
    await answerYes('Cancel');
    expect(api.to(`PUT ${ONE}`)).toHaveLength(0);
    await userEvent.click(await off());
    await answerYes('Take it off');
    await waitFor(() => expect(api.to(`PUT ${ONE}`)).toHaveLength(1));
    expect(last(api)).toEqual([]);
    api.set(`PUT ${ONE}`, { status: 500, body: { error: 'Something went wrong' } });
    await userEvent.click(await off());
    await answerYes('Take it off');
    expect(await screen.findByText('Something went wrong')).toBeInTheDocument();
  });
});

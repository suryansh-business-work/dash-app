import { mockApi } from '@dashapp/platform-ui/testing';
import { act, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Metric } from './api.ts';
import { BehindButton, TileBehind } from './Behind.tsx';
import { API, M, reading, show, tile, toast, window2 } from './fixtures.ts';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const metric: Metric = { source: 'records', portal: 'crm', module: 'deals', measure: 'created' };
const answer = { window: window2, reading: reading(), splits: [{ key: 'stage', label: 'Stage', format: 'number', parts: [{ key: 'won', label: 'Won', value: 9, previous: 2 }] }] };
const open = () => userEvent.click(screen.getByRole('button', { name: 'Behind it: Deals' }));

describe('Behind', () => {
  it('takes a figure apart and lets the AI put it into words', async () => {
    const api = mockApi({
      [`POST ${API}/metrics/behind`]: answer,
      [`POST ${API}/metrics/explain`]: { text: 'Won deals rose.', unsupported: [] },
    });
    show(<BehindButton title="Deals" metric={metric} query="days=30" />);
    await open();
    expect(await screen.findByRole('row', { name: 'Won 9 2 +7' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/metrics/behind`)[0]!.body).toEqual(metric);
    expect(api.to(`POST ${API}/metrics/behind`)[0]!.query.get('days')).toBe('30');
    expect(screen.queryByRole('button', { name: 'Watch it' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Explain the change' }));
    expect(await screen.findByText('Won deals rose.')).toBeInTheDocument();
    expect(screen.queryByText(/Check these numbers/)).not.toBeInTheDocument();
    api.set(`POST ${API}/metrics/explain`, { text: 'It was 99.', unsupported: ['99'] });
    await userEvent.click(screen.getByRole('button', { name: 'Explain the change' }));
    expect(await screen.findByText(/not among the figures: 99\./)).toBeInTheDocument();
    api.set(`POST ${API}/metrics/explain`, { status: 409, body: { error: 'Connect an AI provider first.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Explain the change' }));
    expect(await screen.findByText('Connect an AI provider first.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await act(async () => { await new Promise((done) => setTimeout(done, 300)); });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('says when there are no parts, after trying again', async () => {
    const api = mockApi({ [`POST ${API}/metrics/behind`]: { status: 500, body: { error: 'Something went wrong' } } });
    show(<BehindButton title="Deals" metric={metric} query="days=30" />);
    await open();
    expect(await screen.findByText('Something went wrong')).toBeInTheDocument();
    api.set(`POST ${API}/metrics/behind`, { ...answer, reading: reading({ series: [] }), splits: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText(/not kept in parts/)).toBeInTheDocument();
  });

  it('forgets an answer that comes after it was closed', async () => {
    let tell = () => {};
    vi.stubGlobal('fetch', () => new Promise((_, no) => { tell = () => no(new Error('late')); }));
    show(<BehindButton title="Deals" metric={metric} query="days=30" />);
    await open();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await act(async () => { await new Promise((done) => setTimeout(done, 300)); tell(); });
    expect(screen.queryByText('late')).not.toBeInTheDocument();
  });
});

describe('WatchDialog', () => {
  const start = async () => {
    show(<BehindButton title="Deals" metric={metric} query="days=30" watched={{ tile: 'dashboard-figure', figure: 'd1/won' }} />);
    await open();
    await userEvent.click(screen.getByRole('button', { name: 'Watch it' }));
  };

  it('makes an alert on the figure', async () => {
    const api = mockApi({ [`POST ${API}/metrics/behind`]: answer, [`POST ${M}/alerts`]: { id: 'a1' } });
    await start();
    expect(screen.getByLabelText('Name')).toHaveValue('Deals');
    await userEvent.clear(screen.getByLabelText('Who is mailed'));
    await userEvent.click(screen.getByRole('button', { name: 'Save alert' }));
    expect(await screen.findByText('Write a number')).toBeInTheDocument();
    expect(screen.getByText('Write at least one email address, or a Slack channel')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Line'), '20');
    await userEvent.click(screen.getByRole('button', { name: 'Save alert' }));
    expect(api.to(`POST ${M}/alerts`)).toHaveLength(0);
    await userEvent.type(screen.getByLabelText('Who is mailed'), 'Asha@acme.com, max@acme.com asha@acme.com');
    await userEvent.type(screen.getByLabelText('Slack channel'), '#sales');
    expect(screen.getByText('The change in % against the period before.')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Mail when it'));
    await userEvent.click(screen.getByRole('option', { name: 'Goes below' }));
    expect(screen.getByText('In the same unit as the figure.')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Measured over'));
    await userEvent.click(screen.getByRole('option', { name: '30 days' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save alert' }));
    await toast(/Alert saved/);
    expect(api.to(`POST ${M}/alerts`)[0]!.body).toEqual({ values: {
      tile: 'dashboard-figure', figure: 'd1/won', name: 'Deals', condition: 'below', threshold: 20, days: '30', recipients: ['asha@acme.com', 'max@acme.com'], slackChannel: '#sales', active: true,
    } });
  });

  it('tells a Slack channel only', async () => {
    const api = mockApi({ [`POST ${API}/metrics/behind`]: answer, [`POST ${M}/alerts`]: { id: 'a1' } });
    await start();
    await userEvent.clear(screen.getByLabelText('Who is mailed'));
    await userEvent.type(screen.getByLabelText('Slack channel'), '#sales');
    await userEvent.type(screen.getByLabelText('Line'), '20');
    await userEvent.click(screen.getByRole('button', { name: 'Save alert' }));
    await toast(/Alert saved/);
    expect(api.to(`POST ${M}/alerts`)[0]!.body).toMatchObject({ values: { recipients: [], slackChannel: '#sales' } });
  });

  it('shows what the server does not accept', async () => {
    mockApi({ [`POST ${API}/metrics/behind`]: answer, [`POST ${M}/alerts`]: { status: 422, body: { error: 'Check the fields', fields: { figure: 'Choose a figure you can open' } } } });
    await start();
    await userEvent.type(screen.getByLabelText('Line'), '20');
    await userEvent.click(screen.getByRole('button', { name: 'Save alert' }));
    expect(await screen.findByText(/Choose a figure you can open/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await act(async () => { await new Promise((done) => setTimeout(done, 300)); });
    expect(screen.queryByLabelText('Line')).not.toBeInTheDocument();
  });
});

describe('TileBehind', () => {
  it('is only on figures that can be picked', () => {
    show(<><TileBehind tile={tile('revenue-collected', 'Collected', 1, 1)} query="" /><TileBehind tile={tile('odd', 'Odd', 1, 1)} query="" /><TileBehind tile={tile('testing-coverage', 'Coverage', 1, 1)} query="" /></>);
    expect(screen.getAllByRole('button')).toHaveLength(1);
    expect(screen.getByRole('button', { name: 'Behind it: Collected' })).toBeInTheDocument();
  });
});

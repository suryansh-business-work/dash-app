import { dates, formatMoney } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Meanings } from './desk.ts';
import { admin, definition, FIN, member, settingsAnswer, toast } from './fixtures.ts';
import { MetricsDrawer, showUnit } from './Metrics.tsx';
import { Startup } from './Startup.tsx';

const path = `${FIN}/metrics`;
const month = dates.monthOf(dates.todayKey());
const figures: Meanings = {
  computed: [{ key: 'mrr', meaning: 'What comes in each month', formula: 'invoices that repeat', setting: '' }, { key: 'burn', meaning: '', formula: '', setting: '' }, { key: 'new_leads', label: 'New leads', meaning: 'Leads that came in', formula: '', setting: null }],
  own: [
    { key: 'nps', label: 'NPS', unit: 'number', group: 'Product', meaning: 'How happy they are', formula: 'promoters less detractors', values: [{ month, value: 42 }] },
    { key: 'waiting-list', label: 'Waiting list', unit: 'number', group: 'Product', meaning: '', formula: '', values: [] },
  ],
};
const startup = { from: '2026-12-01', to: '2026-12-12', metrics: { mrr: { value: 2000 } }, settings: {}, own: [], told: [{ key: 'new_leads', label: 'New leads', metric: { value: 31 }, since: '2026-12-01' }] };

describe('MetricsDrawer', () => {
  it('writes each unit its own way', () => {
    expect([showUnit(5, 'money'), showUnit(5, 'pct'), showUnit(5, 'number')]).toEqual([formatMoney(5), '5%', '5']);
  });

  it('explains every figure, and adds, changes and deletes own ones', async () => {
    const api = mockApi({
      [`GET ${FIN}/startup`]: startup, [`GET ${FIN}/settings`]: settingsAnswer(), [`GET ${path}`]: figures, [`DELETE ${path}/nps`]: { deleted: true },
      [`PUT ${path}`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { label: 'This name is taken.' } } },
    });
    renderPage(<Startup title="Startup dashboard" />, { session: admin, definition });
    await screen.findByText('Revenue by month');
    await userEvent.click(screen.getByRole('button', { name: 'What the figures mean' }));
    const drawer = await screen.findByRole('dialog', { name: 'What the figures mean' });
    expect(await within(drawer).findByText('Worked out: invoices that repeat')).toBeInTheDocument();
    expect(within(drawer).getByText(formatMoney(2000))).toBeInTheDocument();
    expect(within(drawer).getByText(`${dates.formatMonth(month)}: 42`)).toBeInTheDocument();
    expect(within(drawer).getByText('New leads')).toBeInTheDocument();
    expect(within(drawer).getByText('31')).toBeInTheDocument();
    expect(within(drawer).getByText('No value yet')).toBeInTheDocument();
    const closed = () => waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(within(drawer).getByRole('button', { name: 'Add a figure' }));
    const add = await screen.findByRole('dialog', { name: 'Add a figure' });
    const save = (dialog: HTMLElement) => userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await save(add);
    expect(await within(add).findByText(/^Name the figure/)).toBeInTheDocument();
    await userEvent.type(within(add).getByLabelText('Name'), 'NPS');
    await save(add);
    expect(await within(add).findByText('This name is taken.')).toBeInTheDocument();
    expect(api.to(`PUT ${path}`)[0]?.body).toEqual({ key: '', label: 'NPS', unit: 'number', group: '', meaning: '', formula: '', month, value: null });
    await userEvent.click(within(add).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Add a figure', hidden: true })).not.toBeInTheDocument());
    await closed();
    api.set(`PUT ${path}`, figures);
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Change NPS' }));
    const change = await screen.findByRole('dialog', { name: 'Change NPS' });
    expect(within(change).getByLabelText('Value that month')).toHaveValue(42);
    fireEvent.change(within(change).getByLabelText('Month'), { target: { value: '2020-01' } });
    expect(within(change).getByLabelText('Value that month')).toHaveValue(null);
    await userEvent.type(within(change).getByLabelText('Value that month'), '38');
    await save(change);
    await closed();
    expect(api.to(`PUT ${path}`)[1]?.body).toMatchObject({ key: 'nps', label: 'NPS', month: '2020-01', value: 38 });
    const remove = async (answer: string) => {
      await userEvent.click(await within(drawer).findByRole('button', { name: 'Delete NPS' }));
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete NPS?' })).getByRole('button', { name: answer }));
    };
    await remove('Cancel');
    await closed();
    expect(api.to(`DELETE ${path}/nps`)).toHaveLength(0);
    await remove('Delete');
    await toast('NPS is deleted.');
    expect(api.to(`DELETE ${path}/nps`)).toHaveLength(1);
    expect(api.to(`GET ${FIN}/startup`).length).toBeGreaterThan(1);
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 40_000);

  it('opens before the figures came', async () => {
    mockApi({ [`GET ${FIN}/startup`]: { status: 500, body: { error: 'Not now.' } }, [`GET ${FIN}/settings`]: settingsAnswer(), [`GET ${path}`]: figures });
    renderPage(<Startup title="Startup dashboard" />, { session: member, definition });
    await screen.findByText('Not now.');
    await userEvent.click(screen.getByRole('button', { name: 'What the figures mean' }));
    expect(await screen.findByText('What comes in each month')).toBeInTheDocument();
  });

  it('only explains to members', async () => {
    mockApi({ [`GET ${path}`]: { ...figures, own: figures.own.slice(0, 1) } });
    const first = renderPage(<MetricsDrawer names={{}} onClose={() => undefined} onChange={() => undefined} />, { session: member, definition });
    expect(await screen.findByText('mrr')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Add|Change|Delete/ })).not.toBeInTheDocument();
    first.unmount();
    mockApi({ [`GET ${path}`]: { ...figures, own: [] } });
    renderPage(<MetricsDrawer names={{}} onClose={() => undefined} onChange={() => undefined} />, { session: admin, definition });
    expect(await screen.findByText(/None yet. Add one/)).toBeInTheDocument();
  });
});

import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { HeatCell, RiskOverviewData } from './api.ts';
import { definition, LEGAL, member } from './fixtures.ts';
import { RiskOverview } from './RiskOverview.tsx';

const PATH = `GET ${LEGAL}/risk-overview`;
const none = { count: 0, items: [] };
const quiet: RiskOverviewData = { findings: none, risks: none, actions: none, before: [], after: [], audits: [], lastReview: null };
const cell = (likelihood: number, impact: number, count: number, band: HeatCell['band']): HeatCell => ({ likelihood, impact, count, band });

const open = () => renderPage(<RiskOverview title="Risk overview" />, { definition, session: member });

describe('Risk overview', () => {
  it('shows what is late, the heat maps, the audits and the last review', async () => {
    mockApi({
      [PATH]: {
        findings: { count: 3, items: [{ id: 'f1', title: 'No fire drill', number: 'FND-000001', due: '2026-11-01', owner: 'asha@acme.com' }, { id: 'f2', title: 'Old backups', number: 'FND-000002', due: '2026-11-03', owner: '' }] },
        risks: { count: 1, items: [{ id: 'r1', title: 'Data leak', number: 'RSK-000001', due: '2026-10-01', owner: '' }] },
        actions: { count: 1, items: [{ id: 'x1', title: 'Hire a safety officer', number: '', due: '2026-10-05', owner: 'ravi@acme.com' }] },
        before: [cell(4, 5, 2, 'critical')],
        after: [cell(2, 5, 2, 'high')],
        audits: [{ standard: 'iso-9001', label: 'ISO 9001 (quality)', done: 2, planned: 1 }, { standard: 'iso-14001', label: 'ISO 14001', done: 0, planned: 0 }, { standard: '', label: 'No standard', done: 0, planned: 1 }],
        lastReview: { id: 'm1', title: 'Second half 2026', heldOn: '2026-09-01', decisions: 'Buy a scanner', nextOn: '2027-03-01' },
      } satisfies RiskOverviewData,
    });
    open();
    const findings = within(await screen.findByRole('list', { name: 'Late findings' }));
    expect(findings.getByText('No fire drill')).toBeInTheDocument();
    expect(findings.getByText(/FND-000001.*asha@acme.com/)).toBeInTheDocument();
    expect(findings.getByText(/no owner/)).toBeInTheDocument();
    expect(findings.getByText('and 1 more')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the list: Late findings' })).toHaveAttribute('href', '/o/acme/findings');
    expect(screen.getByText('Data leak')).toBeInTheDocument();
    expect(screen.getByText('Hire a safety officer')).toBeInTheDocument();
    const before = within(screen.getByRole('table', { name: 'Open risks before controls' }));
    expect(before.getByRole('cell', { name: 'Likelihood 4, impact 5, critical: 2' })).toHaveTextContent('2');
    expect(before.getAllByRole('cell')).toHaveLength(25);
    expect(within(screen.getByRole('table', { name: 'Open risks now' })).getByRole('cell', { name: 'Likelihood 2, impact 5, high: 2' })).toBeInTheDocument();
    expect(screen.getByText('2 done in the last year, 1 planned')).toBeInTheDocument();
    expect(screen.getAllByText('None this year')).toHaveLength(1);
    expect(screen.getByText('Buy a scanner')).toBeInTheDocument();
    expect(screen.getByText(/Held on .*, the next one on /)).toBeInTheDocument();
  });

  it('says so when nothing is late and nothing was reviewed yet', async () => {
    mockApi({ [PATH]: quiet });
    open();
    expect(await screen.findByText('No corrective action is late.')).toBeInTheDocument();
    expect(screen.getByText('Every risk was reviewed in time.')).toBeInTheDocument();
    expect(screen.getByText('Nothing from a management review is late.')).toBeInTheDocument();
    expect(screen.getByText('The list of standards is empty.')).toBeInTheDocument();
    expect(screen.getByText('No management review is written down yet.')).toBeInTheDocument();
  });

  it('leaves out what a short review does not say', async () => {
    mockApi({ [PATH]: { ...quiet, lastReview: { id: 'm1', title: 'First', heldOn: '2026-09-01', decisions: '', nextOn: '' } } });
    open();
    expect(await screen.findByText('First')).toBeInTheDocument();
    expect(screen.queryByText(/the next one/)).not.toBeInTheDocument();
  });
});

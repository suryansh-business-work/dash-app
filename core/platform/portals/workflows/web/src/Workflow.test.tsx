import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useLocation } from 'react-router-dom';
import { describe, expect, it } from 'vitest';
import type { Flow } from './api.ts';
import { admin, API, catalog, figures, flow, live, member, run } from './fixtures.ts';
import { Workflow } from './Workflow.tsx';

const FLOW = `${API}/flows/w1`;
const Where = () => <output>{useLocation().pathname}</output>;
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
/** Presses `name` on the page and `answer` in the question it asks. */
const ask = async (name: string, answer: string) => {
  await userEvent.click(button(name));
  await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: answer }));
  await gone();
};

async function show(f: Flow = flow(), routes: Record<string, unknown> = {}, session = admin) {
  const api = mockApi({ [`GET ${FLOW}`]: f, [`GET ${API}/flow-catalog`]: catalog, [`GET ${API}/flow-runs`]: { items: [], total: 0, page: 1, pageSize: 25 }, ...routes });
  renderPage(<><Workflow /><Where /></>, { session, path: '/o/acme/workflows/w1' });
  await screen.findByRole('heading', { name: 'Lead triage', level: 1 });
  return api;
}

describe('a workflow', () => {
  it('says what went wrong and tries again', async () => {
    const api = mockApi({ [`GET ${FLOW}`]: flow() });
    renderPage(<Workflow />, { session: admin, path: '/o/acme/workflows/w1' });
    expect(await screen.findByText(/No mock for GET .*flow-catalog/)).toBeInTheDocument();
    api.set(`GET ${API}/flow-catalog`, catalog);
    await userEvent.click(button(/again|retry/i));
    expect(await screen.findByRole('heading', { name: 'Lead triage' })).toBeInTheDocument();
  });

  it('goes live and is paused by an owner or admin', async () => {
    const api = await show(flow(), { [`POST ${FLOW}/live`]: flow({ live: live() }), [`DELETE ${FLOW}/live`]: flow() });
    expect(screen.queryByRole('button', { name: 'Run' })).not.toBeInTheDocument();
    await userEvent.click(button('Make it live'));
    await screen.findByRole('button', { name: 'Pause' });
    await ask('Pause', 'Cancel');
    expect(api.to(`DELETE ${FLOW}/live`)).toHaveLength(0);
    await ask('Pause', 'Pause');
    expect(await screen.findByRole('button', { name: 'Make it live' })).toBeInTheDocument();
  });

  it('says when it could not go live', async () => {
    const f = flow({ live: live({ revision: 2, skipped: 'Too many runs today.', skippedAt: '2026-12-02T10:00:00Z' }) });
    await show(f, { [`POST ${FLOW}/live`]: { status: 422, body: { error: 'Fix the drawing first.' } } });
    expect(screen.getByText(/version 2 is live/)).toBeInTheDocument();
    expect(screen.getByText(/Too many runs today/)).toBeInTheDocument();
    await userEvent.click(button('Make version 3 live'));
    expect(await screen.findByText('Fix the drawing first.')).toBeInTheDocument();
  });

  it('cannot be tested or go live with unsaved changes', async () => {
    await show(flow({ issues: [{ node: 'ask', level: 'warning', message: 'Hm' }] }));
    expect(button('Test')).toBeEnabled();
    await userEvent.click(button('Tidy up'));
    expect(screen.getByText(/with changes that are not saved/)).toBeInTheDocument();
    expect(button('Test')).toBeDisabled();
    expect(button('Make it live')).toBeDisabled();
  });

  it('runs the live version, or tests the newest, and opens the run', async () => {
    const api = await show(flow({ live: live() }), { [`POST ${FLOW}/run`]: run('r7') });
    await ask('Test', 'Cancel');
    await userEvent.click(button('Run'));
    const dialog = within(await screen.findByRole('dialog'));
    await userEvent.type(dialog.getByLabelText(/Amount/), '5');
    await userEvent.click(dialog.getByRole('button', { name: 'Run' }));
    await waitFor(() => expect(screen.getByText('/o/acme/runs/r7')).toBeInTheDocument());
    expect(api.to(`POST ${FLOW}/run`)[0].body).toEqual({ inputs: { amount: 5 }, test: false });
  });

  it('is copied', async () => {
    const other = flow();
    other.workflow = { ...other.workflow, id: 'w9' };
    const api = await show(flow(), { [`POST ${API}/flows`]: { status: 500, body: { error: 'Broken' } } });
    await userEvent.click(button('Copy'));
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    api.set(`POST ${API}/flows`, other);
    await userEvent.click(button('Copy'));
    expect(await screen.findByText('/o/acme/workflows/w9')).toBeInTheDocument();
    expect(api.to(`POST ${API}/flows`)[0].body).toEqual({ copyOf: 'w1' });
  });

  it('is deleted after a question', async () => {
    const api = await show(flow(), { [`DELETE ${FLOW}`]: { status: 409, body: { error: 'Stop its runs first.' } } });
    await ask('Delete', 'Cancel');
    await ask('Delete', 'Delete');
    expect(await screen.findByText('Stop its runs first.')).toBeInTheDocument();
    api.set(`DELETE ${FLOW}`, { ok: true });
    await ask('Delete', 'Delete');
    expect(await screen.findByText('/o/acme/workflows')).toBeInTheDocument();
  });

  it('leaves going live to owners and admins', async () => {
    await show(flow({ may: { edit: true, manage: false, run: false } }), {}, member);
    expect(screen.getByText('An owner or admin makes it live once it is ready.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Make it live' })).not.toBeInTheDocument();
  });

  it('has its runs, figures, versions and details in tabs', async () => {
    await show(flow(), { [`GET ${FLOW}/figures`]: figures(), [`GET ${FLOW}/ideas`]: { items: [] }, [`GET ${FLOW}/revisions`]: { items: [] } });
    for (const [tab, text] of [['Runs', 'No runs here yet.'], ['Figures', 'Can you trust it?'], ['Versions', 'Note'], ['About', 'Answer fast']]) {
      await userEvent.click(screen.getByRole('tab', { name: tab }));
      expect(await screen.findByText(text)).toBeInTheDocument();
    }
  });
});

import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { TrustList, TrustRow } from './api.ts';
import { API, catalog, step } from './fixtures.ts';
import { asksFirst, TrustSwitch } from './Trust.tsx';

const READ = `GET ${API}/flows/w1/trust`;
const SAVE = `PUT ${API}/flows/w1/trust`;
const change = step('move', 'change_record', { config: { portal: 'crm', module: 'leads' } });
const row = (over: Partial<TrustRow> = {}): TrustRow => ({ node: 'move', trusted: false, changed: false, by: null, at: null, allowed: 0, refused: 0, ...over });
const list = (over: Partial<TrustRow> = {}, mayChange = true): TrustList => ({ items: [row(over)], revision: 3, mayChange });
const toggle = () => screen.findByRole('switch', { name: /Trust this step/ });

function show(answer: unknown, props: Partial<Parameters<typeof TrustSwitch>[0]> = {}) {
  const api = mockApi({ [READ]: answer, [SAVE]: list({ trusted: true }) });
  renderPage(<TrustSwitch org="acme" flow="w1" step={change} dirty={false} {...props} />);
  return api;
}

describe('trusting a step', () => {
  it('is only about steps that ask first', () => {
    const asking = { ...catalog, askFirst: ['crm'] };
    expect(asksFirst(change, asking)).toBe(true);
    expect(asksFirst(change, catalog)).toBe(false);
    expect(asksFirst(step('a', 'agent', { config: { records: ['hr.x', ' CRM.leads'] } }), asking)).toBe(true);
    expect(asksFirst(step('a', 'agent', { config: { message: true } }), catalog)).toBe(true);
    expect(asksFirst(step('a', 'agent'), asking)).toBe(false);
    expect(asksFirst(step('a', 'http'), asking)).toBe(false);
  });

  it('is given after a question, and taken back at once', async () => {
    const api = show(list({ allowed: 4, refused: 1 }));
    expect(await screen.findByText('People allowed it 4 times and refused it 1 times.')).toBeInTheDocument();
    await userEvent.click(await toggle());
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(SAVE)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await toggle());
    api.set(READ, list({ trusted: true, by: 'dev@acme.com', at: '2026-12-02T10:00:00Z' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Trust this step' }));
    expect(await screen.findByText(/^Trusted by dev@acme.com on/)).toBeInTheDocument();
    expect(api.to(SAVE)[0].body).toEqual({ node: 'move', trusted: true, revision: 3 });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(READ, list());
    await userEvent.click(await toggle());
    await waitFor(() => expect(api.to(SAVE)[1].body).toMatchObject({ trusted: false }));
    expect(await screen.findByText('Nobody was asked about it yet.')).toBeInTheDocument();
  });

  it('warns that an agent may be led by texts from outside', async () => {
    const agent = step('move', 'agent', { config: { message: true } });
    show(list(), { step: agent });
    await userEvent.click(await toggle());
    expect(await screen.findByText(/depend on texts from outside/)).toBeInTheDocument();
  });

  it('waits for the drawing to be saved, and for an owner or admin', async () => {
    show(list({ changed: true, by: 'dev@acme.com' }, false), { dirty: true });
    expect(await toggle()).toBeDisabled();
    for (const text of ['Save the drawing first.', 'An owner or admin decides this.', /trusted it before it was changed/]) expect(screen.getByText(text)).toBeInTheDocument();
  });

  it('knows nothing of a step that is not saved', async () => {
    show(list(), { step: { ...change, id: 'new' } });
    expect(await screen.findByText(/Save the drawing to trust it/)).toBeInTheDocument();
  });

  it('says what went wrong', async () => {
    const api = show({ status: 500, body: { error: 'Broken' } });
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    api.set(READ, list());
    await userEvent.click(screen.getByRole('button', { name: /again|retry/i }));
    expect(await toggle()).toBeEnabled();
  });
});

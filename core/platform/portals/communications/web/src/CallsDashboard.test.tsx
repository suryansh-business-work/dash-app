import { formatMoney } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { answerRate, CallsDashboard } from './CallsDashboard.tsx';
import { duration } from './common.tsx';
import { API, definition, forbidden, member } from './fixtures.ts';

const PATH = `${API}/calls/stats`;
const WORDS = `${API}/calls/words`;
const carrier = { provider: 'Vobiz', calls: 4, answered: 3, failed: 1, ai_calls: 2, talk_seconds: 185, cost: 6, currency: 'INR', costed_calls: 3, avg_cost_per_call: 2 };
const stats = {
  days: 30, from: '2026-11-12T00:00:00Z', to: '2026-12-12T00:00:00Z', providers: [carrier],
  aiLatency: { turns: 2, avg_stt_ms: 100, avg_llm_first_token_ms: 250, avg_tts_first_audio_ms: 120, avg_total_ms: 600, p95_total_ms: 800 },
};
const none = { ...stats, providers: [], aiLatency: { turns: 0, avg_stt_ms: null, avg_llm_first_token_ms: null, avg_tts_first_audio_ms: null, avg_total_ms: null, p95_total_ms: null } };

describe('Calls dashboard', () => {
  it("shows each carrier's calls and the AI agent's speed", async () => {
    const api = mockApi({ [`GET ${PATH}`]: stats, [`GET ${WORDS}`]: { automatic: false } });
    renderPage(<CallsDashboard title="Calls dashboard" />, { definition, session: member });
    expect(await screen.findByRole('heading', { name: 'Vobiz' })).toBeInTheDocument();
    expect(screen.getByText('3 (75%)')).toBeInTheDocument();
    expect(screen.getByText('3m 05s')).toBeInTheDocument();
    expect(screen.getByText('800 ms')).toBeInTheDocument();
    expect(api.to(`GET ${PATH}`)[0]?.query.get('days')).toBe('30');
    await userEvent.click(screen.getByRole('button', { name: '90 days' }));
    expect(api.to(`GET ${PATH}`).at(-1)?.query.get('days')).toBe('90');
  });

  it('says when the choice about transcripts cannot be read', async () => {
    const api = mockApi({ [`GET ${PATH}`]: stats, [`GET ${WORDS}`]: { status: 500, body: { error: 'Not now.' } } });
    renderPage(<CallsDashboard title="Calls dashboard" />, { definition, session: member });
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    api.set(`GET ${WORDS}`, { automatic: true });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('switch', { name: 'Write down every recorded call' })).toBeChecked();
  });

  it('says when nothing was placed', async () => {
    mockApi({ [`GET ${PATH}`]: none });
    renderPage(<CallsDashboard title="Calls dashboard" />, { definition, session: member });
    expect(await screen.findByText('No call was placed in the last 30 days.')).toBeInTheDocument();
    expect(screen.getByText('No AI call turns in this period.')).toBeInTheDocument();
  });

  it('says when a carrier placed nothing or has no prices yet', async () => {
    const idle = { ...carrier, provider: 'Exotel', calls: 0, answered: 0, failed: 0, ai_calls: 0, talk_seconds: 0, cost: 0, currency: '', costed_calls: 0, avg_cost_per_call: null };
    mockApi({ [`GET ${PATH}`]: { ...stats, providers: [idle] } });
    renderPage(<CallsDashboard title="Calls dashboard" />, { definition, session: member });
    expect(await screen.findByRole('heading', { name: 'Exotel' })).toBeInTheDocument();
    expect(screen.getByText('Answered').nextElementSibling).toHaveTextContent(/^0$/);
    expect(screen.getByText('Not priced yet')).toBeInTheDocument();
    expect(screen.getByText('Average per answered call').nextElementSibling).toHaveTextContent('—');
  });

  it('prices calls in rupees when the carrier names no currency', async () => {
    mockApi({ [`GET ${PATH}`]: { ...stats, providers: [{ ...carrier, currency: '' }] } });
    renderPage(<CallsDashboard title="Calls dashboard" />, { definition, session: member });
    await screen.findByRole('heading', { name: 'Vobiz' });
    expect(screen.getByText('Cost').nextElementSibling).toHaveTextContent(formatMoney(6, 'INR'));
  });

  it('shows a refusal', async () => {
    mockApi({ [`GET ${PATH}`]: forbidden });
    renderPage(<CallsDashboard title="Calls dashboard" />, { definition, session: member });
    expect(await screen.findByText('You do not have access to this organization in this portal.')).toBeInTheDocument();
  });

  it('lets an admin have every recorded call written down', async () => {
    const api = mockApi({ [`GET ${PATH}`]: none, [`GET ${WORDS}`]: { automatic: false }, [`PUT ${WORDS}`]: { status: 500, body: { error: 'Try again.' } } });
    renderPage(<CallsDashboard title="Calls dashboard" />, { definition, session: sessionAs('communications', 'admin') });
    const choice = await screen.findByRole('switch', { name: 'Write down every recorded call' });
    await userEvent.click(choice);
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    api.set(`PUT ${WORDS}`, { automatic: true });
    api.set(`GET ${WORDS}`, { automatic: true });
    await userEvent.click(choice);
    await waitFor(() => expect(choice).toBeChecked());
    expect(api.to(`PUT ${WORDS}`).at(-1)?.body).toEqual({ automatic: true });
  });

  it('shows a member the choice without letting them change it', async () => {
    mockApi({ [`GET ${PATH}`]: none, [`GET ${WORDS}`]: { automatic: true } });
    renderPage(<CallsDashboard title="Calls dashboard" />, { definition, session: member });
    expect(await screen.findByRole('switch', { name: 'Write down every recorded call' })).toBeDisabled();
  });

  it('works out the answer rate and the talk time', () => {
    expect(answerRate(carrier)).toBe(75);
    expect(answerRate({ ...carrier, calls: 0, answered: 0 })).toBeNull();
    expect(duration(42)).toBe('42s');
    expect(duration(3725)).toBe('1h 02m');
  });
});

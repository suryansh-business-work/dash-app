import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { options } from '../fixtures.ts';
import type { Reviewed, ReviewPage } from './api.ts';
import { Review } from './Review.tsx';

vi.setConfig({ testTimeout: 30_000 });

const PATH = '/api/o/acme/speech/jobs/j1/review';
const review: Reviewed = {
  overall: 64, outdated: true, summary: 'They agreed on Monday.', commitments: ['Send the offer'], objections: [], nextSteps: ['Call on Monday'], by: 'max@acme.com', at: 1_766_000_000_000,
  scores: [
    { criterion: 'closing', ai: 70, why: 'A clear day.', quote: 'See you on Monday', corrected: null },
    { criterion: 'clarity', ai: 40, why: 'Too fast.', quote: '', corrected: { score: 60, why: 'It was fine', by: 'olga@acme.com', at: 1 } },
  ],
};
const page = (over: Partial<ReviewPage> = {}): ReviewPage => ({
  figures: {
    speakers: [
      { speaker: 'Asha', talkMs: 60_000, share: 75, words: 130, wordsPerMinute: 130, fillers: 4, interruptions: 1, longestMs: 20_000 },
      { speaker: '', talkMs: 20_000, share: 25, words: 40, wordsPerMinute: 120, fillers: 0, interruptions: 0, longestMs: 8_000 },
    ],
    pauses: 3, silentMs: 9_000,
  },
  criteria: [{ key: 'closing', label: 'Ends with a clear next step', weight: 20 }, { key: 'clarity', label: 'Clear and easy to follow', weight: 20 }],
  review, canManage: true, ...over,
});
const open = () => renderPage(<Review id="j1" />, options());
const click = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));

describe('How a conversation went', () => {
  it('counts pace and pauses, and asks the AI for a review', async () => {
    const api = mockApi({ [`GET ${PATH}`]: page({ review: null }), [`POST ${PATH}`]: page() });
    open();
    expect(await screen.findByText('No review yet')).toBeInTheDocument();
    const speakers = screen.getByRole('table', { name: 'Speakers' });
    expect(within(speakers).getByText('75% (1:00.0)')).toBeInTheDocument();
    expect(within(speakers).getByText('Not named')).toBeInTheDocument();
    api.set(`GET ${PATH}`, page());
    await click('Review with AI');
    expect(await screen.findByText('They agreed on Monday.')).toBeInTheDocument();
    expect(screen.getByText('Send the offer')).toBeInTheDocument();
    expect(screen.queryByText('Doubts and objections')).not.toBeInTheDocument();
    expect(screen.getByText(/lines were changed after this review/)).toBeInTheDocument();
    expect(screen.getByText('60 (AI: 40)')).toBeInTheDocument();
    expect(screen.getByText('“See you on Monday”')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Review again' })).toBeEnabled();
  });

  it('says why the AI did not answer', async () => {
    mockApi({ [`GET ${PATH}`]: page({ review: { ...review, outdated: false, summary: '', scores: [] } }), [`POST ${PATH}`]: { status: 502, body: { error: 'No AI is connected.' } } });
    open();
    expect(await screen.findByText('The conversation says too little to score it.')).toBeInTheDocument();
    await click('Review again');
    expect(await screen.findByText('No AI is connected.')).toBeInTheDocument();
  });

  it('lets a manager correct a score', async () => {
    const api = mockApi({ [`GET ${PATH}`]: page(), [`PUT ${PATH}`]: page() });
    open();
    await click('Correct Ends with a clear next step');
    let dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save score' }));
    expect(await within(dialog).findByText('Say why this score is right.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await click('Correct Clear and easy to follow');
    dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save score' }));
    expect(await screen.findByText('Score saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)[0]?.body).toEqual({ criterion: 'clarity', score: 60, why: 'It was fine' });
  });

  it('goes back to the score of the AI', async () => {
    const api = mockApi({ [`GET ${PATH}`]: page(), [`PUT ${PATH}`]: { status: 409, body: { error: 'There is no review yet.' } } });
    open();
    await click('Correct Clear and easy to follow');
    await click("Use the AI's score");
    expect(await screen.findByText('There is no review yet.')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)[0]?.body).toEqual({ criterion: 'clarity', score: null, why: '' });
  });

  it('shows a member the scores only, and a problem when it cannot be read', async () => {
    const api = mockApi({ [`GET ${PATH}`]: page({ canManage: false }) });
    const { unmount } = open();
    expect(await screen.findByText('60 (AI: 40)')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Correct/ })).not.toBeInTheDocument();
    unmount();
    api.set(`GET ${PATH}`, { status: 500, body: { error: 'It is down.' } });
    open();
    expect(await screen.findByText('It is down.')).toBeInTheDocument();
  });
});

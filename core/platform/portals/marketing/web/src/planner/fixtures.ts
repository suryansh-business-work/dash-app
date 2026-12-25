/** A planner with two accounts and every setting filled, for the page tests. */
import { record } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { Planner, PostDetail, PostRow } from './api.ts';

export const planner: Planner = {
  goals: [{ network: 'instagram', goal: 3, published: 1, planned: 1 }],
  best: [{ weekday: 2, time: '18:00', posts: 4, engagement: 120 }],
  settings: {
    approvalRequired: false, parameters: ['Clear'], minScore: 70, autoCheck: false, times: [{ weekday: 1, time: '09:30', network: '' }], labels: ['launch', 'offer'], labelColors: { launch: '#1565c0' },
    hashtagGroups: [{ name: 'Brand', tags: ['acme', 'new'] }], goals: { instagram: 3 }, voice: 'Friendly', version: 2,
  },
  rules: [
    { id: 'instagram', name: 'Instagram', max: 2200, media: 'any', text: false, formats: ['post', 'carousel', 'reel', 'story'], most: 3, pictures: false, drops: '', comment: true, removable: false },
    { id: 'linkedin', name: 'LinkedIn', max: 3000, media: '', text: true, formats: ['post', 'carousel'], most: 20, pictures: true, drops: 'video', comment: true, removable: true },
    { id: 'x', name: 'X', max: 20, media: '', text: false, formats: ['post'], most: 1, pictures: false, drops: 'all', comment: true, removable: true },
  ],
  guard: { paused: false, reason: '', by: '', at: '' },
  accounts: [{ id: 'a1', name: 'Acme shop', network: 'instagram', status: 'connected' }, { id: 'a2', name: null, network: 'instagram', status: 'connected' }],
  offset: 330,
  manager: true,
};

export const post = (id: string, values: PostRow['values'], more: Partial<PostRow> = {}): PostRow => ({ ...record({ network: 'instagram', status: 'draft', ...values }, { id }), ...more });

export const detail = (values: PostRow['values'], more: Partial<PostDetail> = {}): PostDetail => ({
  post: post('p1', { title: 'Launch', text: 'We are open', ...values }),
  problems: {},
  facts: { comparedWith: 0, weekday: null, hour: null, characters: 11, hashtags: 0, figures: [{ key: 'views', value: null, average: null }] },
  check: null,
  analysis: null,
  approvals: [],
  tasks: [],
  ...more,
});

/** Picks an option of a select field. */
export async function choose(label: string | RegExp, option: string | RegExp, scope: HTMLElement = document.body): Promise<void> {
  await userEvent.click(within(scope).getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
}

/** Reads a message and closes it, so the next one can show. */
export async function dismiss(text: string): Promise<void> {
  const toast = (await screen.findByText(text)).closest<HTMLElement>('.MuiAlert-root')!;
  await userEvent.click(within(toast).getByRole('button', { name: 'Close', hidden: true }));
}

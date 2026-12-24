import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { definition } from './fixtures.ts';
import { WarmupPlan } from './WarmupPlan.tsx';
import { plan, W } from './warmupFixtures.ts';

const PATH = `GET ${W}/plan`;
const boss = sessionAs('communications', 'admin', 'boss@acme.com');
const open = (answer: unknown = plan) => {
  const api = mockApi({ [PATH]: answer });
  renderPage(<WarmupPlan />, { definition, session: boss });
  return api;
};
const field = (name: string) => screen.getByLabelText(name);
const retype = async (name: string, value: string) => {
  await userEvent.clear(field(name));
  if (value) await userEvent.type(field(name), value);
};
const answerDialog = async (name: string) => {
  await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
};
afterEach(() => vi.unstubAllGlobals());

describe('warm-up plan', () => {
  it('shows the plan as it is saved', async () => {
    open();
    expect(await screen.findByLabelText('Emails on the first day')).toHaveValue(5);
    expect(field('More each day')).toHaveValue(2);
    expect(field('Most a day')).toHaveValue(40);
    expect(field('Answered (%)')).toHaveValue(30);
    expect(field('Pause a mailbox at (% failed)')).toHaveValue(3);
    expect(field('Sending starts')).toHaveValue('09:00');
    expect(field('Sending ends')).toHaveValue('19:00');
    expect(field('Weekdays only')).not.toBeChecked();
    expect(field('Time zone')).toHaveValue('Europe/London');
    expect(field('Gmail label')).toHaveValue('Warm-up');
    expect(screen.getByRole('checkbox', { name: /^English/ })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: /^Hindi/ })).not.toBeChecked();
    expect(screen.getByText('wu-4821')).toBeInTheDocument();
    expect(screen.getByText(/plan changed /)).toBeInTheDocument();
  });

  it('saves a changed plan', async () => {
    const api = open();
    const PUT = `PUT ${W}/plan`;
    await screen.findByLabelText('Emails on the first day');
    await retype('Emails on the first day', '10');
    await retype('Most a day', '60');
    await retype('Gmail label', 'Warm');
    await userEvent.click(field('Weekdays only'));
    await userEvent.click(screen.getByRole('checkbox', { name: /^Hindi/ }));
    await userEvent.click(screen.getByRole('checkbox', { name: /^English/ }));
    api.set(PUT, { ...plan, startPerDay: 10, updatedAt: '2026-12-24T09:00:00Z' });
    api.set(PATH, { ...plan, startPerDay: 10, updatedAt: '2026-12-24T09:00:00Z' });
    await userEvent.click(screen.getByRole('button', { name: 'Save the plan' }));
    expect(await screen.findByText('The plan is saved. It counts from the next round.')).toBeInTheDocument();
    expect(api.to(PUT)[0]!.body).toEqual({
      startPerDay: 10, rampPerDay: 2, maxPerDay: 60, replyRate: 30, weekdaysOnly: true, windowStart: '09:00', windowEnd: '19:00', timezone: 'Europe/London', label: 'Warm',
      languages: ['hindi'], pauseFailureRate: 3,
    });
    await waitFor(() => expect(field('Emails on the first day')).toHaveValue(10));
  });

  it('checks every field before it sends', async () => {
    const api = open();
    await screen.findByLabelText('Emails on the first day');
    await retype('Emails on the first day', '0');
    await retype('More each day', '11');
    await retype('Most a day', '101');
    await retype('Answered (%)', '101');
    await retype('Pause a mailbox at (% failed)', '51');
    await retype('Sending starts', '');
    await retype('Gmail label', 'x');
    await userEvent.click(screen.getByRole('checkbox', { name: /^English/ }));
    await userEvent.click(screen.getByRole('button', { name: 'Save the plan' }));
    for (const text of [
      'Start with 1 to 100 emails a day.', 'Add 0 to 10 emails a day.', 'Use 1 to 100 emails a day.', 'The reply rate is a percentage, 0 to 100.', 'Pause between 1% and 50% failed sends.',
      'Use a time like 09:00.', 'The Gmail label needs 2 to 40 characters.', 'Choose at least one language.',
    ]) expect(await screen.findByText(text)).toBeInTheDocument();
    expect(api.to(`PUT ${W}/plan`)).toHaveLength(0);
  });

  it('wants the most a day to be at least the start, and the window to end after it starts', async () => {
    open();
    await screen.findByLabelText('Emails on the first day');
    await retype('Emails on the first day', '50');
    await retype('Sending ends', '08:00');
    await userEvent.click(screen.getByRole('button', { name: 'Save the plan' }));
    expect(await screen.findByText('The most a day cannot be below the number to start with.')).toBeInTheDocument();
    expect(screen.getByText('The window must end after it starts.')).toBeInTheDocument();
  });

  it('shows what the server refused', async () => {
    const api = open();
    await screen.findByLabelText('Emails on the first day');
    api.set(`PUT ${W}/plan`, { status: 422, body: { error: 'Choose a real time zone.', fields: { timezone: 'Choose a real time zone.' } } });
    await userEvent.click(screen.getByRole('button', { name: 'Save the plan' }));
    expect((await screen.findAllByText('Choose a real time zone.')).length).toBeGreaterThan(0);
  });

  it('makes a new tag only after it is confirmed', async () => {
    const api = open();
    const TAG = `POST ${W}/plan/tag`;
    await screen.findByText('wu-4821');
    await userEvent.click(screen.getByRole('button', { name: 'Make a new tag' }));
    expect(await screen.findByText(/Mail that was sent already is still found by its old tag/)).toBeInTheDocument();
    await answerDialog('Cancel');
    expect(api.to(TAG)).toHaveLength(0);
    api.set(TAG, { status: 500, body: { error: 'Could not make a tag.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Make a new tag' }));
    await answerDialog('Make a new tag');
    expect(await screen.findByText('Could not make a tag.')).toBeInTheDocument();
    api.set(TAG, { ...plan, tag: 'wu-9999' });
    api.set(PATH, { ...plan, tag: 'wu-9999', updatedAt: '2026-12-24T09:00:00Z' });
    await userEvent.click(screen.getByRole('button', { name: 'Make a new tag' }));
    await answerDialog('Make a new tag');
    expect(await screen.findByText('wu-9999')).toBeInTheDocument();
    expect(screen.queryByText('Could not make a tag.')).not.toBeInTheDocument();
  });

  it('offers time zones even where the browser cannot list them', async () => {
    const real = Intl.supportedValuesOf;
    Object.defineProperty(Intl, 'supportedValuesOf', { value: undefined, configurable: true });
    try {
      open({ ...plan, timezone: 'UTC' });
      expect(await screen.findByLabelText('Time zone')).toHaveValue('UTC');
    } finally {
      Object.defineProperty(Intl, 'supportedValuesOf', { value: real, configurable: true });
    }
  });

  it('says when it does not load, and tries again', async () => {
    const api = open({ status: 403, body: { error: 'Only owners and admins can do this.' } });
    expect(await screen.findByText('Only owners and admins can do this.')).toBeInTheDocument();
    api.set(PATH, plan);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByLabelText('Emails on the first day')).toBeInTheDocument();
  });
});

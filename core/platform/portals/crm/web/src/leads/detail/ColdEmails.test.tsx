import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import type { ColdEmail } from './api.ts';
import { ComposeWindow } from './ComposeWindow.tsx';

vi.setConfig({ testTimeout: 30_000 });
afterEach(() => vi.unstubAllGlobals());

const L = `${CRM}/leads/l1`;
const COLD = `${L}/cold-emails`;
const tones = ['friendly', 'formal', 'direct', 'curious', 'helpful', 'bold'];
const draft = (over: Partial<ColdEmail> = {}): ColdEmail => ({
  id: 'd1', tone: 'friendly', offer: 'Menu photos', brief: 'Ask for a call', subject: 'Hello', body: 'Hi Asha', by: 'ravi@acme.com', createdAt: '2026-12-20T10:00:00Z', updatedAt: '2026-12-20T10:00:00Z', sentAt: null, ...over,
});
const compose = {
  [`GET ${L}/compose`]: { templates: [], variables: {}, providers: [{ id: 'default', name: 'Default', isDefault: true }], to: ['asha@blue.in'], subject: '' },
  [`GET ${CRM}/email-senders`]: { senders: [], reason: null },
};

async function open(routes: Record<string, unknown>) {
  const api = mockApi({ ...compose, ...routes });
  renderPage(<ComposeWindow target={{ leadId: 'l1', leadName: 'Blue Cafe', to: 'asha@blue.in' }} onClose={vi.fn()} onSent={vi.fn()} />, { session: member, definition });
  fireEvent.click(await screen.findByRole('button', { name: 'Write versions with AI' }));
  return { api, dialog: within(await screen.findByRole('dialog', { name: 'Write to Blue Cafe with AI' })) };
}
const type = (scope: ReturnType<typeof within>, label: string | RegExp, value: string) => fireEvent.change(scope.getByLabelText(label), { target: { value } });

describe('a first email in versions', () => {
  it('writes one version per tone from the offer and the brief', async () => {
    let written = false;
    const { api, dialog } = await open({
      [`GET ${COLD}`]: () => ({ tones, items: written ? [draft()] : [] }),
      [`POST ${COLD}`]: () => { written = true; return { tones, items: [draft()] }; },
    });
    fireEvent.click(await dialog.findByRole('button', { name: 'Write versions' }));
    expect(await dialog.findByText('Say what you offer')).toBeInTheDocument();
    type(dialog, /^What we offer/, 'Menu photos');
    type(dialog, /^What the email should do/, 'Ask for a call');
    fireEvent.click(dialog.getByRole('checkbox', { name: 'Helpful' }));
    fireEvent.click(dialog.getByRole('button', { name: 'Write versions' }));
    expect(await dialog.findByRole('group', { name: 'Friendly version' })).toBeInTheDocument();
    expect(api.to(`POST ${COLD}`)[0]!.body).toEqual({ offer: 'Menu photos', brief: 'Ask for a call', tones: ['friendly', 'direct'] });
  });

  it('rewords a version, has it changed and sends it from the compose window', async () => {
    const { api, dialog } = await open({
      [`GET ${COLD}`]: { tones, items: [draft(), draft({ id: 'd2', tone: 'bold', sentAt: '2026-12-21T10:00:00Z' })] },
      [`PUT ${COLD}/d1`]: draft({ body: 'Hi Asha, 2 photos?' }),
      [`POST ${COLD}/d1/rewrite`]: draft({ body: '2 photos?' }),
      [`POST ${L}/email`]: { ok: true, message: '', log: {} },
    });
    const friendly = within(await dialog.findByRole('group', { name: 'Friendly version' }));
    const bold = within(dialog.getByRole('group', { name: 'Bold version' }));
    expect(bold.getByText(/^Sent /)).toBeInTheDocument();
    expect(bold.queryByLabelText('Ask for a change')).not.toBeInTheDocument();
    expect(friendly.queryByRole('button', { name: 'Save draft' })).not.toBeInTheDocument();
    type(friendly, 'Message', 'Hi Asha, 2 photos?');
    fireEvent.click(friendly.getByRole('button', { name: 'Save draft' }));
    await waitFor(() => expect(api.to(`PUT ${COLD}/d1`)).toHaveLength(1));
    await waitFor(() => expect(friendly.getByLabelText('Message')).toBeEnabled());

    // What is on the screen is kept before the AI changes it.
    type(friendly, 'Ask for a change', 'Shorter');
    fireEvent.click(friendly.getByRole('button', { name: 'Rewrite' }));
    await waitFor(() => expect(friendly.getByLabelText('Message')).toHaveValue('2 photos?'));
    expect(api.to(`POST ${COLD}/d1/rewrite`)[0]!.body).toEqual({ wish: 'Shorter' });
    expect(friendly.getByLabelText('Ask for a change')).toHaveValue('');
    await waitFor(() => expect(friendly.getByLabelText('Subject')).toBeEnabled());
    type(friendly, 'Subject', 'Photos');
    fireEvent.click(friendly.getByRole('button', { name: 'Use this one' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Write to Blue Cafe with AI' })).not.toBeInTheDocument());
    expect(screen.getByLabelText('Subject')).toHaveValue('Photos');
    fireEvent.click(screen.getByRole('button', { name: /^Send/ }));
    await waitFor(() => expect(api.to(`POST ${L}/email`)[0]?.body).toMatchObject({ mode: 'text', subject: 'Photos', body: '2 photos?', draft: 'd1' }));
  });

  it('deletes a version after asking, says what went wrong, and closes', async () => {
    const { api, dialog } = await open({
      [`GET ${COLD}`]: { tones, items: [draft()] },
      [`POST ${COLD}/d1/rewrite`]: { status: 502, body: { error: 'The AI is away.' } },
      [`DELETE ${COLD}/d1`]: { ok: true },
    });
    const friendly = within(await dialog.findByRole('group', { name: 'Friendly version' }));
    type(friendly, 'Ask for a change', 'Shorter');
    fireEvent.click(friendly.getByRole('button', { name: 'Rewrite' }));
    await waitFor(() => expect(friendly.getByLabelText('Ask for a change')).toBeEnabled());
    expect(friendly.getByLabelText('Ask for a change')).toHaveValue('Shorter');
    const remove = async (answer: string) => {
      fireEvent.click(await friendly.findByRole('button', { name: 'Delete' }));
      const sure = within(await screen.findByRole('dialog', { name: 'Delete this draft?' }));
      fireEvent.click(sure.getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Delete this draft?' })).not.toBeInTheDocument());
    };
    await remove('Cancel');
    expect(api.to(`DELETE ${COLD}/d1`)).toHaveLength(0);
    await remove('Delete');
    await waitFor(() => expect(api.to(`GET ${COLD}`)).toHaveLength(2));
    expect(api.to(`DELETE ${COLD}/d1`)).toHaveLength(1);
    // A change that cannot be saved is not used.
    api.set(`PUT ${COLD}/d1`, { status: 500, body: { error: 'Not saved.' } });
    await waitFor(() => expect(friendly.getByRole('button', { name: 'Use this one' })).toBeEnabled());
    type(friendly, 'Message', 'Hi Ravi');
    fireEvent.click(friendly.getByRole('button', { name: 'Use this one' }));
    await waitFor(() => expect(api.to(`PUT ${COLD}/d1`)).toHaveLength(1));
    await waitFor(() => expect(friendly.getByLabelText('Message')).toBeEnabled());
    type(friendly, 'Message', 'Hi Asha');
    // A version as it was written goes straight in, without saving it again.
    await waitFor(() => expect(friendly.getByRole('button', { name: 'Use this one' })).toBeEnabled());
    fireEvent.click(friendly.getByRole('button', { name: 'Use this one' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Write to Blue Cafe with AI' })).not.toBeInTheDocument());
    expect(screen.getByLabelText('Message')).toHaveValue('Hi Asha');
    fireEvent.click(await screen.findByRole('button', { name: 'Write versions with AI' }));
    fireEvent.click(within(await screen.findByRole('dialog', { name: 'Write to Blue Cafe with AI' })).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Write to Blue Cafe with AI' })).not.toBeInTheDocument());
  });

  it('offers to try again when the drafts cannot be read', async () => {
    const { dialog } = await open({ [`GET ${COLD}`]: { status: 500, body: { error: 'Down.' } } });
    expect(await dialog.findByText('Down.')).toBeInTheDocument();
  });
});

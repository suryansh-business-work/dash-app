import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, owner } from '../fixtures.ts';
import { AiAnswering, type Answering } from './AiAnswering.tsx';

vi.setConfig({ testTimeout: 30_000 });

const PATH = `${CRM}/settings/ai-answering`;
const PROMPTS = `POST ${CRM}/call-prompts/table`;
const off: Answering = { when: 'never', prompt: '', instructions: '', firstMessage: '', newLeads: true, number: '', revision: 0, canManage: true };
const on: Answering = { ...off, when: 'unanswered', instructions: 'Take a message', number: '+14155550100', revision: 1 };
const rows = [{ id: 'p1', name: 'Desk', active: true }, { id: 'p2', name: 'Old', active: false }];
const show = (session = owner) => renderPage(<AiAnswering title="Incoming calls" />, { session, definition });

describe('the AI agent on incoming calls', () => {
  it('is switched on with what it should say, and off again', async () => {
    const api = mockApi({ [`GET ${PATH}`]: off, [`PUT ${PATH}`]: on, [PROMPTS]: { rows, total: 2 } });
    show();
    await userEvent.click(await screen.findByRole('radio', { name: 'When nobody takes the call' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Write what the agent should do, or pick a call prompt')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Call prompt' }));
    expect(screen.queryByRole('option', { name: 'Old' })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('option', { name: 'Desk' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'First sentence' }), 'Hello');
    api.set(`GET ${PATH}`, on);
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved. The AI agent answers at +14155550100.')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)[0]!.body).toEqual({ when: 'unanswered', prompt: 'p1', instructions: '', firstMessage: 'Hello', newLeads: true, revision: 0 });
    expect(await screen.findByText('The agent also answers at +14155550100.')).toBeInTheDocument();

    api.set(`PUT ${PATH}`, { ...off, revision: 2 });
    await userEvent.click(screen.getByRole('radio', { name: 'Never' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved. The AI agent takes no calls.')).toBeInTheDocument();
  });

  it('is read only for members, also without the prompts, and can be loaded again', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { status: 500, body: { error: 'Something went wrong.' } }, [PROMPTS]: { status: 500, body: { error: 'Down.' } } });
    show(member);
    expect(await screen.findByText('Something went wrong.')).toBeInTheDocument();
    api.set(`GET ${PATH}`, { ...on, canManage: false });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(screen.getByRole('textbox', { name: /What it should do/ })).toBeDisabled());
    expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
  });
});

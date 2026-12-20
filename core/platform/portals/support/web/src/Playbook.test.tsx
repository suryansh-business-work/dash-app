import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { agent, API, definition, M, page, stubEvents } from './fixtures.ts';
import { Playbook } from './Playbook.tsx';

const cost = record({ question: 'What does it cost?', answer: 'The first month is free.', category: 'pricing', tags: ['fee'], active: true }, { id: 'p1', version: 3 });
const old = record({ question: 'Old price', answer: 'Ten a month.', category: 'general', active: false }, { id: 'p2' });
const LIST = `GET ${M('playbook')}`;
const ASK = `POST ${API}/playbook/ask`;
const DELETE = `DELETE ${M('playbook')}/p1`;
const show = () => renderPage(<Playbook title="Playbook" />, { session: agent, definition });

describe('Playbook', () => {
  it('lists what the team says, and finds it by words and category', async () => {
    const api = mockApi({ [LIST]: { ...page([cost, old]), total: 130 } });
    show();
    const entry = await screen.findByRole('button', { name: /What does it cost\?/ });
    expect(entry).toHaveTextContent('Pricing');
    expect(screen.getByRole('button', { name: /Old price/ })).toHaveTextContent('General · Not in use');
    expect(screen.getByText('The first 2 of 130. Search to find the others.')).toBeInTheDocument();
    await userEvent.click(entry);
    expect(entry).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('The first month is free.')).toBeInTheDocument();
    api.set(LIST, page([]));
    fireEvent.change(screen.getByLabelText('Search the playbook'), { target: { value: 'zoo' } });
    expect(await screen.findByText('Nothing in the playbook matches.')).toBeInTheDocument();
    expect(api.to(LIST).at(-1)?.query.get('q')).toBe('zoo');
    fireEvent.change(screen.getByLabelText('Search the playbook'), { target: { value: '' } });
    await userEvent.click(screen.getByLabelText('Category'));
    await userEvent.click(screen.getByRole('option', { name: 'Pricing' }));
    await waitFor(() => expect(api.to(LIST).at(-1)?.query.toString()).toContain('pricing'));
    expect(screen.getByText('Nothing in the playbook matches.')).toBeInTheDocument();
  });

  it('says when it is empty or cannot be loaded, and loads again', async () => {
    const send = stubEvents();
    const api = mockApi({ [LIST]: { status: 500, body: { error: 'Database down' } } });
    show();
    expect(await screen.findByText('Database down')).toBeInTheDocument();
    api.set(LIST, page([]));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText(/^The playbook is empty/)).toBeInTheDocument();
    api.set(LIST, page([cost]));
    send('record', { module: 'playbook', id: 'p1', action: 'created' });
    expect(await screen.findByText('What does it cost?')).toBeInTheDocument();
  });

  it('answers a question with the entries it is from, or says it does not know', async () => {
    const api = mockApi({ [LIST]: page([]), [ASK]: { status: 409, body: { error: 'AI is not connected.' } } });
    show();
    const ask = screen.getByRole('button', { name: 'Ask AI' });
    await userEvent.click(ask);
    expect(await screen.findByText('Enter a question')).toBeInTheDocument();
    expect(api.to(ASK)).toHaveLength(0);
    fireEvent.change(screen.getByLabelText('What does the customer ask?'), { target: { value: 'Which fee is there?' } });
    await userEvent.click(ask);
    expect(await screen.findByText('AI is not connected.')).toBeInTheDocument();
    api.set(ASK, { known: false, answer: "I don't know. The playbook says nothing about this.", sources: [] });
    await userEvent.click(ask);
    expect(await screen.findByText(/^I don't know/)).toBeInTheDocument();
    expect(screen.queryByText('From:')).not.toBeInTheDocument();
    api.set(ASK, { known: true, answer: 'Nothing for the first month.', sources: [{ id: 'p1', question: 'What does it cost?' }] });
    await userEvent.click(ask);
    expect(await screen.findByText('Nothing for the first month.')).toBeInTheDocument();
    expect(api.to(ASK).at(-1)?.body).toEqual({ question: 'Which fee is there?' });
    await userEvent.click(screen.getByRole('button', { name: 'What does it cost?' }));
    const search = screen.getByLabelText('Search the playbook');
    expect(search).toHaveValue('What does it cost?');
    expect(search).toHaveFocus();
  });

  it('adds an entry', async () => {
    const ADD = `POST ${M('playbook')}`;
    const api = mockApi({ [LIST]: page([]), [ADD]: cost });
    show();
    await userEvent.click(screen.getByRole('button', { name: 'New entry' }));
    const dialog = within(screen.getByRole('dialog', { name: 'New entry' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Write what customers ask')).toBeInTheDocument();
    expect(dialog.getByText('Write what we say')).toBeInTheDocument();
    fireEvent.change(dialog.getByLabelText('What customers ask'), { target: { value: 'What does it cost?' } });
    fireEvent.change(dialog.getByLabelText('What we say'), { target: { value: 'The first month is free.' } });
    await userEvent.type(dialog.getByLabelText('Other words for it'), 'fee{Enter}');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(ADD)[0]?.body).toEqual({ values: { question: 'What does it cost?', answer: 'The first month is free.', category: 'general', tags: ['fee'], active: true } });
  });

  it('changes an entry at the version it was read, or leaves it', async () => {
    const SAVE = `PUT ${M('playbook')}/p1`;
    const api = mockApi({ [LIST]: page([cost]), [SAVE]: cost });
    show();
    const open = async () => {
      await userEvent.click(await screen.findByRole('button', { name: /What does it cost\?/ }));
      await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
      return within(screen.getByRole('dialog', { name: 'Edit entry' }));
    };
    await userEvent.click((await open()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    await userEvent.click(screen.getByLabelText('In use'));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(SAVE)[0]?.body).toMatchObject({ values: { question: 'What does it cost?', category: 'pricing', active: false }, version: 3 });
  });

  it('deletes an entry once it is sure', async () => {
    const api = mockApi({ [LIST]: page([cost]), [DELETE]: { status: 409, body: { error: 'It was changed by someone else' } } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: /What does it cost\?/ }));
    const answer = async (button: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
      const ask = within(await screen.findByRole('dialog', { name: 'Delete “What does it cost?”?' }));
      await userEvent.click(ask.getByRole('button', { name: button }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await answer('Cancel');
    expect(api.to(DELETE)).toHaveLength(0);
    await answer('Delete');
    expect(await screen.findByText('It was changed by someone else')).toBeInTheDocument();
    api.set(DELETE, { status: 204 });
    api.set(LIST, page([]));
    await answer('Delete');
    expect(await screen.findByText(/^The playbook is empty/)).toBeInTheDocument();
    expect(api.to(DELETE)[0]?.query.get('version')).toBe('3');
  });
});

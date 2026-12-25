import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { agent, API } from './fixtures.ts';
import { LearningComments } from './LearningComments.tsx';

const AT = `GET ${API}/learnings/l1/comments`;
const bad = { id: 'c1', author: 'Troll', text: 'Buy my shoes', at: '2026-12-10T10:00:00Z' };

describe('Comments of a learning', () => {
  it('removes one with a reason', async () => {
    const remove = `POST ${API}/learnings/l1/comments/c1/remove`;
    const api = mockApi({ [AT]: { items: [bad] }, [remove]: { items: [] } });
    const changed = vi.fn();
    renderPage(<LearningComments learning="l1" onChanged={changed} />, { session: agent });
    const press = async () => userEvent.click(await screen.findByRole('button', { name: 'Remove the comment of Troll' }));
    await press();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press();
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.click(dialog.getByRole('button', { name: 'Remove' }));
    expect(await dialog.findByText('Say why')).toBeInTheDocument();
    fireEvent.change(dialog.getByLabelText('Reason'), { target: { value: 'Advert' } });
    api.set(AT, { items: [] });
    await userEvent.click(dialog.getByRole('button', { name: 'Remove' }));
    expect(await screen.findByText('No comments.')).toBeInTheDocument();
    expect(api.to(remove)[0]?.body).toEqual({ reason: 'Advert' });
    expect(changed).toHaveBeenCalledOnce();
  });

  it('says when they cannot be read', async () => {
    mockApi({ [AT]: { status: 500, body: { error: 'Comments are down' } } });
    renderPage(<LearningComments learning="l1" onChanged={() => undefined} />, { session: agent });
    expect(await screen.findByText('Comments are down')).toBeInTheDocument();
  });
});

import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../fixtures.ts';
import { FindAddress } from './FindAddress.tsx';

const FIND = `POST ${CRM}/places/find`;
const click = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));

describe('Find address', () => {
  it('looks an address up and hands over the map link of the place picked', async () => {
    const onPick = vi.fn();
    const api = mockApi({ [FIND]: { status: 400, body: { error: 'No maps connection yet' } } });
    renderPage(<FindAddress start="Baner, Pune" onPick={onPick} />, { session: member, definition });
    await click('Find address');
    const box = await screen.findByRole('textbox', { name: 'Address' });
    expect(box).toHaveValue('Baner, Pune');
    await click('Find');
    expect(await screen.findByText('No maps connection yet')).toBeInTheDocument();
    api.set(FIND, { items: [], provider: 'HERE' });
    await click('Find');
    expect(await screen.findByText(/Nothing found/)).toBeInTheDocument();
    api.set(FIND, { items: [{ name: '12 Baner Road, Pune', lat: 18.559, lng: 73.7868 }], provider: 'HERE' });
    await userEvent.clear(box);
    expect(screen.getByRole('button', { name: 'Find' })).toBeDisabled();
    await userEvent.type(box, '12 Baner Road');
    await click('Find');
    await userEvent.click(await screen.findByRole('button', { name: /12 Baner Road, Pune/ }));
    expect(onPick).toHaveBeenCalledWith('https://www.google.com/maps?q=18.559,73.7868');
    expect(api.to(FIND).at(-1)!.body).toEqual({ address: '12 Baner Road' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await click('Find address');
    await userEvent.click(await screen.findByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

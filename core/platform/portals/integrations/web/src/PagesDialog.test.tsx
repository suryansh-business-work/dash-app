import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PagesDialog } from './PagesDialog.tsx';
import type { Connection } from './types.ts';

const RUN = 'POST /api/o/acme/connections/c1/run';
const connection = { id: 'c1', name: 'Cafe pages', provider: 'facebook', slot: 'facebook' } as Connection;
const pages = (chosen: string) => ({ ok: true, data: { pages: [{ id: '1', name: 'Cafe', chosen: chosen === '1' }, { id: '2', name: 'Bakery', chosen: chosen === '2' }] } });
const open = () => renderPage(<PagesDialog org="acme" connection={connection} onClose={() => undefined} />);

describe('choosing the Page of a social connection', () => {
  it('shows the Pages and posts as another one', async () => {
    const api = mockApi({ [RUN]: pages('1') });
    open();
    expect(await screen.findByText('Cafe')).toBeInTheDocument();
    expect(screen.getByText('In use')).toBeInTheDocument();
    api.set(RUN, pages('2'));
    await userEvent.click(screen.getByRole('button', { name: 'Post as Bakery' }));
    expect(await screen.findByText('Posts go out as Bakery from now on.')).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Post as Cafe' })).toBeInTheDocument();
    expect(api.to(RUN).map((c) => c.body)).toEqual([
      { kind: 'social.pages', args: {} }, { kind: 'social.choose-page', args: { page: '2' } }, { kind: 'social.pages', args: {} },
    ]);
  });

  it('says why a Page was not taken, and stays as it was', async () => {
    const api = mockApi({ [RUN]: pages('1') });
    open();
    await screen.findByText('Bakery');
    api.set(RUN, { status: 400, body: { error: 'That Page is not shared with the app.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Post as Bakery' }));
    expect(await screen.findByText('That Page is not shared with the app.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Post as Bakery' })).toBeEnabled();
  });

  it('says when there is none, or they cannot be read', async () => {
    const api = mockApi({ [RUN]: { ok: true, data: { pages: [] } } });
    open().unmount();
    open();
    expect(await screen.findByText('No Page you can post to.')).toBeInTheDocument();
    api.set(RUN, { status: 400, body: { error: 'LinkedIn said no.' } });
    open();
    expect(await screen.findByText('LinkedIn said no.')).toBeInTheDocument();
  });
});

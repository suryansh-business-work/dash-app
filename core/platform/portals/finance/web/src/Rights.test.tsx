import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { custom } from './custom.tsx';
import { admin, byStatus, definition, FIN, M, member, settingsAnswer } from './fixtures.ts';

const ME = `GET ${FIN}/access/me`;
const READS = 'You can read Finance but not change it. Ask an owner or admin for more.';
const routes = (me: unknown) => ({
  [ME]: me,
  [`GET ${M('budgets')}`]: { items: [record({ name: 'Marketing', amount: 100 }, { id: 'b1' })], total: 1, page: 1, pageSize: 25 },
  [`GET ${M('rentals')}`]: byStatus({ booked: [] }), 'GET /api/o/acme/views/finance.rentals': { items: [] }, [`GET ${FIN}/settings`]: settingsAnswer(),
});
const show = (id: string, session = member) => {
  const Page = custom[id]!;
  return renderPage(<Page title="The page" />, { session, definition });
};

describe('Someone who may only read Finance', () => {
  it('is told so, and sees no button that changes something', async () => {
    mockApi(routes({ readOnly: true }));
    const first = show('budgets');
    expect(await screen.findByText(READS)).toBeInTheDocument();
    expect(await screen.findByText('Marketing')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^New/ })).not.toBeInTheDocument();
    first.unmount();
    show('rentals');
    expect(await screen.findByText(READS)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'New rental' })).not.toBeInTheDocument();
    // One sentence about it is enough.
    expect(screen.queryByText(/Only an owner or admin of the organization/)).not.toBeInTheDocument();
  });

  it('does not show a button before the answer is known', async () => {
    let answer: (v: unknown) => void = () => undefined;
    const api = mockApi(routes(() => new Promise((done) => { answer = done; })));
    show('rentals');
    await waitFor(() => expect(api.to(ME)).toHaveLength(1));
    expect(screen.queryByRole('button', { name: 'New rental' })).not.toBeInTheDocument();
    answer({ readOnly: false });
    expect(await screen.findByRole('button', { name: 'New rental' })).toBeInTheDocument();
    expect(screen.queryByText(READS)).not.toBeInTheDocument();
  });

  it('leaves it to the server when the answer does not come', async () => {
    mockApi(routes({ status: 500, body: { error: 'Down' } }));
    show('budgets');
    expect(await screen.findByRole('button', { name: /^New/ })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'The page' })).toBeInTheDocument();
  });

  it('is never asked about an owner or admin', async () => {
    const api = mockApi(routes({ readOnly: false }));
    show('budgets', admin);
    expect(await screen.findByRole('button', { name: /^New/ })).toBeInTheDocument();
    expect(api.to(ME)).toHaveLength(0);
  });
});

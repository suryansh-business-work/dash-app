import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { AlertRules } from './AlertRules.tsx';
import { FaqSubmissions } from './FaqSubmissions.tsx';
import { agent, API, definition, M, page, rows, T } from './fixtures.ts';
import { MailAutomation } from './MailAutomation.tsx';

/** Ticks every row of the page, presses a bulk action and says yes to the question. */
async function onAll(action: string) {
  await userEvent.click(await screen.findByLabelText('Select all rows on this page'));
  // The bar over the table comes first; rows may have the same action.
  await userEvent.click((await screen.findAllByRole('button', { name: action }))[0]!);
}
const sayYes = async () => {
  const dialog = await screen.findByRole('dialog');
  await userEvent.click(within(dialog).getAllByRole('button').at(-1)!);
};

describe('Many rows at once', () => {
  const asked = [record({ question: 'Refunds?', status: 'new' }, { id: 'q1' }), record({ question: 'Hours?', status: 'new' }, { id: 'q2' })];

  it('sets questions aside and says what could not be', async () => {
    const BULK = `POST ${API}/table/faq-submissions/bulk`;
    const api = mockApi({ [T('faq-submissions')]: rows(asked), [BULK]: { changed: 1, failed: [{ id: 'q2', error: 'This question is already an FAQ.' }] } });
    renderPage(<FaqSubmissions title="Questions" />, { definition, session: agent });
    await screen.findByText('Refunds?');
    await onAll('Ignore');
    expect(await screen.findByText('Set 2 questions aside?')).toBeInTheDocument();
    await sayYes();
    expect(await screen.findByText('1 question set aside, 1 could not be: This question is already an FAQ.')).toBeInTheDocument();
    expect(api.to(BULK)[0]!.body).toEqual({ selection: { ids: ['q1', 'q2'] }, action: 'ignore' });
  });

  it('switches alert rules on and off, and deletes them', async () => {
    const rules = [record({ name: 'One', event: 'ticket-created', channel: 'slack', destination: '#a', active: true }, { id: 'r1' })];
    const BULK = `POST ${API}/table/alert-rules/bulk`;
    const api = mockApi({ [T('alert-rules')]: rows(rules), [`GET ${M('alert-rules')}`]: page([]), [`GET ${API}/alert-rules/results`]: { items: {} }, [BULK]: { changed: 2, failed: [] } });
    renderPage(<AlertRules title="Alert rules" />, { definition, session: agent });
    await screen.findByText('One');
    await onAll('Switch off');
    expect(await screen.findByText('2 rules switched off.')).toBeInTheDocument();
    await onAll('Switch on');
    expect(await screen.findByText('2 rules switched on.')).toBeInTheDocument();
    await userEvent.click(await screen.findByLabelText('Select all rows on this page'));
    const bar = screen.getAllByRole('button', { name: 'Delete' });
    await userEvent.click(bar[0]!);
    await sayYes();
    await waitFor(() => expect(api.to(BULK).map((c) => (c.body as { action: string }).action)).toEqual(['off', 'on', 'delete']));
  });
});

describe('The email accounts behind the mailboxes', () => {
  it('says which one works, which one does not and why', async () => {
    const box = (mailbox: string, id: string) => record({ mailbox, fromInbox: true, active: true, ticketType: 'support' }, { id });
    const at = '2026-12-10T10:00:00Z';
    mockApi({
      [T('mailboxes')]: rows([box('help@acme.com', 'm1'), box('sales@acme.com', 'm2'), box('new@acme.com', 'm3'), box('ok@acme.com', 'm4')]),
      [`GET ${API}/mail/addresses`]: {
        items: [],
        inboxes: [
          { mailbox: 'help@acme.com', taken: true, lastAt: at, state: 'failed', why: 'The password was changed' },
          { mailbox: 'sales@acme.com', taken: true, lastAt: at, state: 'expiring', why: 'Sign in again before 1 January' },
          { mailbox: 'ok@acme.com', taken: true, lastAt: at, state: 'connected', why: null },
        ],
      },
    });
    renderPage(<MailAutomation title="Mail" />, { definition, session: agent });
    const row = async (name: string) => within((await screen.findByText(name, { selector: 'td, td *' })).closest('tr')!);
    expect((await row('help@acme.com')).getByText('Connected inbox stopped working')).toBeInTheDocument();
    expect((await row('help@acme.com')).getByText('The password was changed')).toBeInTheDocument();
    expect((await row('sales@acme.com')).getByText('Connected inbox, sign-in ends soon')).toBeInTheDocument();
    expect((await row('new@acme.com')).getByText('Connected inbox, no email heard yet')).toBeInTheDocument();
    expect((await row('ok@acme.com')).getByText('Connected inbox')).toBeInTheDocument();
    expect(screen.getAllByRole('alert').map((a) => a.textContent)).toContain('help@acme.com: its email account stopped working. sales@acme.com: the sign-in of its email account ends soon. An admin puts it right in Integrations.');
  });
});

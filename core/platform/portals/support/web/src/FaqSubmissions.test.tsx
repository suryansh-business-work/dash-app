import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { FaqSubmissions } from './FaqSubmissions.tsx';
import { definition, agent, API, lastQuery, rows, T } from './fixtures.ts';

const asked = record({ question: 'How do refunds work?', email: 'asha@example.com', page: 'pricing', status: 'new' }, { id: 'q1' });
const render = () => renderPage(<FaqSubmissions title="FAQ submissions" />, { definition, session: agent });

describe('FAQ submissions', () => {
  it('lists new questions', async () => {
    const api = mockApi({ [T('faq-submissions')]: rows([asked]) });
    render();
    expect(await screen.findByText('How do refunds work?')).toBeInTheDocument();
    expect(screen.getByText('pricing')).toBeInTheDocument();
    expect(lastQuery(api, 'faq-submissions').filters).toEqual([{ field: 'status', op: 'eq', value: 'new' }]);
  });

  it('says when there is nothing to answer', async () => {
    mockApi({ [T('faq-submissions')]: rows([]) });
    render();
    expect(await screen.findByText('No questions here.')).toBeInTheDocument();
  });

  it('answers a question as an FAQ', async () => {
    const api = mockApi({
      [T('faq-submissions')]: rows([asked]),
      [`POST ${API}/faq-submissions/q1/convert`]: { submission: asked, faq: record({}, { id: 'f1' }) },
    });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Answer as FAQ' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByLabelText('Question')).toHaveValue('How do refunds work?');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Publish FAQ' }));
    expect(await within(dialog).findByText('Answer is required')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Answer'), 'Within 5 working days.');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Publish FAQ' }));
    await screen.findByRole('button', { name: 'Answer as FAQ' });
    expect(api.to(`POST ${API}/faq-submissions/q1/convert`)[0]?.body).toEqual({ question: 'How do refunds work?', answer: 'Within 5 working days.', category: 'general', active: true });
  });

  it('sets a question aside, and shows a refusal', async () => {
    const api = mockApi({
      [T('faq-submissions')]: rows([asked]),
      [`POST ${API}/faq-submissions/q1/ignore`]: { status: 409, body: { error: 'This question is already an FAQ.' } },
    });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Ignore' }));
    expect(await screen.findByText('This question is already an FAQ.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/faq-submissions/q1/ignore`)).toHaveLength(1);
  });

  it('shows an anonymous question without a page, and sets a question aside', async () => {
    const anon = record({ question: 'Do you ship abroad?', status: 'new' }, { id: 'q2' });
    const api = mockApi({ [T('faq-submissions')]: rows([anon]), [`POST ${API}/faq-submissions/q2/ignore`]: { submission: anon } });
    render();
    const row = (await screen.findByText('Do you ship abroad?')).closest('tr')!;
    expect(within(row).getByText('Anonymous')).toBeInTheDocument();
    expect(within(row).getByText('—')).toBeInTheDocument();
    await userEvent.click(within(row).getByRole('button', { name: 'Ignore' }));
    await vi.waitFor(() => expect(api.to(T('faq-submissions'))).toHaveLength(2));
  });

  it('offers no Ignore for a question already set aside, and none at all for an answered one', async () => {
    mockApi({
      [T('faq-submissions')]: rows([
        record({ question: 'Set aside', status: 'ignored' }, { id: 'q3' }),
        record({ question: 'Answered', status: 'converted' }, { id: 'q4' }),
      ]),
    });
    render();
    const aside = (await screen.findByText('Set aside')).closest('tr')!;
    expect(within(aside).getByRole('button', { name: 'Answer as FAQ' })).toBeInTheDocument();
    expect(within(aside).queryByRole('button', { name: 'Ignore' })).not.toBeInTheDocument();
    expect(within(screen.getByText('Answered').closest('tr')!).queryByRole('button')).not.toBeInTheDocument();
  });

  it('shows when the questions cannot be loaded', async () => {
    mockApi({ [T('faq-submissions')]: { status: 500, body: { error: 'Questions are down' } } });
    render();
    expect(await screen.findByText('Questions are down')).toBeInTheDocument();
  });

  it('publishes an edited question in another category, hidden, or closes on Cancel', async () => {
    const api = mockApi({
      [T('faq-submissions')]: rows([asked]),
      [`POST ${API}/faq-submissions/q1/convert`]: { submission: asked, faq: record({}, { id: 'f1' }) },
    });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Answer as FAQ' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Answer as FAQ' }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Question'), { target: { value: 'How long do refunds take?' } });
    fireEvent.change(within(dialog).getByLabelText('Answer'), { target: { value: 'Five working days.' } });
    await userEvent.click(within(dialog).getByLabelText('Category'));
    await userEvent.click(await screen.findByRole('option', { name: 'Billing' }));
    await userEvent.click(within(dialog).getByLabelText('Show it on the help pages'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Publish FAQ' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/faq-submissions/q1/convert`)[0]?.body).toEqual({ question: 'How long do refunds take?', answer: 'Five working days.', category: 'billing', active: false });
  });
});

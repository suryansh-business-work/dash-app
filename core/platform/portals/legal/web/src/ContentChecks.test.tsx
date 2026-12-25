import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { ContentCheck } from './api.ts';
import { ContentChecks } from './ContentChecks.tsx';
import { definition, LEGAL, M, member, page } from './fixtures.ts';

const LIST = `GET ${M}/content-checks`;
const CHECK = `POST ${LEGAL}/content-check`;
const warned = record({ subject: 'Room 4', decision: 'warn', flagCount: 2, origin: 'app', ai: 'off', excerpt: 'Call me on 98765 43210' }, { id: 'c1' });
const clear: ContentCheck = { ok: true, decision: 'clear', flags: [], ai: { state: 'off' } };
const found: ContentCheck = {
  ok: false, decision: 'warn', id: 'c2', ai: { state: 'concern' },
  flags: [{ kind: 'phone', found: '98765 43210', message: 'This looks like a phone number.' }, { kind: 'ai', found: '', message: 'It asks people to pay elsewhere.' }],
};
const open = () => renderPage(<ContentChecks title="Content checks" />, { definition, session: member });

async function tryText(text: string) {
  await userEvent.click(await screen.findByRole('button', { name: 'Check a text' }));
  const dialog = screen.getByRole('dialog');
  fireEvent.change(within(dialog).getByLabelText('The text to check'), { target: { value: text } });
  await userEvent.click(within(dialog).getByRole('button', { name: 'Check the text' }));
  return dialog;
}

describe('Content checks', () => {
  it('lists the texts that were warned about and says when there are none', async () => {
    mockApi({ [LIST]: page([warned]) });
    open();
    expect(await screen.findByText('Room 4')).toBeInTheDocument();
    expect(screen.getByText('Call me on 98765 43210')).toBeInTheDocument();
  });

  it('says so when nothing was warned about', async () => {
    mockApi({ [LIST]: page([]) });
    open();
    expect(await screen.findByText('Nothing was warned about yet.')).toBeInTheDocument();
  });

  it('checks a text and tells what was found, then lists it', async () => {
    const api = mockApi({ [LIST]: page([]), [CHECK]: found });
    open();
    await screen.findByText('Nothing was warned about yet.');
    const dialog = await tryText('Call 98765 43210');
    expect(await within(dialog).findByText('The check found 2 things to warn about.')).toBeInTheDocument();
    expect(within(dialog).getByText('98765 43210')).toBeInTheDocument();
    expect(within(dialog).getByText('It asks people to pay elsewhere.')).toBeInTheDocument();
    expect(within(dialog).getByText('The AI read it too and found a problem.')).toBeInTheDocument();
    expect(api.to(CHECK)[0]?.body).toEqual({ subject: '', text: 'Call 98765 43210' });
    await waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(1));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says a clear text can be published, and when the AI could not read it', async () => {
    mockApi({ [LIST]: page([]), [CHECK]: { ...clear, ai: { state: 'unavailable', error: 'No AI connected' } } });
    open();
    const dialog = await tryText('A quiet room');
    expect(await within(dialog).findByText('Nothing found. This text can be published.')).toBeInTheDocument();
    expect(within(dialog).getByText('The AI could not read it: No AI connected')).toBeInTheDocument();
  });

  it('says one finding in the singular and an AI that found nothing', async () => {
    mockApi({ [LIST]: page([]), [CHECK]: { ok: false, decision: 'warn', ai: { state: 'clear' }, flags: [{ kind: 'link', found: 'example.com', message: 'This looks like a link.' }] } });
    open();
    const dialog = await tryText('see example.com');
    expect(await within(dialog).findByText('The check found 1 thing to warn about.')).toBeInTheDocument();
    expect(within(dialog).getByText('The AI read it too and found nothing.')).toBeInTheDocument();
  });

  it('names a kind it does not know as it is, and asks for a text', async () => {
    mockApi({ [LIST]: page([]), [CHECK]: { ok: false, decision: 'warn', ai: { state: 'off' }, flags: [{ kind: 'odd' as 'link', found: 'x', message: 'Odd.' }] } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Check a text' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Check the text' }));
    expect(await screen.findByText('Enter the text to check')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('The text to check'), { target: { value: 'x' } });
    await userEvent.click(screen.getByRole('button', { name: 'Check the text' }));
    expect(await screen.findByText('odd')).toBeInTheDocument();
  });
});

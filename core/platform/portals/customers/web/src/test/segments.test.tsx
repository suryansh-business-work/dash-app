import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { custom } from '../custom.tsx';
import { offerSchema } from '../Segments.tsx';
import { answer, API, click, here, ida, list, M, open, pick, rec, type } from './fixtures.tsx';

const segments = { [`GET ${M}/segments`]: list(rec('g1', { name: 'Regulars', people: 2 })) };
const page = `GET ${API}/segments/g1`;
const two = { segment: rec('g1', { name: 'Regulars' }), items: [ida, rec('c2', { name: 'Ida M', visits: 0, spent: 0 })], total: 2 };

describe('segments', () => {
  it('show who is in one now', async () => {
    open(custom.segments!, 'segments', { ...segments, [page]: two }, 'member');
    await waitFor(async () => { await pick('Segment', 'Regulars'); });
    expect(await screen.findByText('Regulars: 2')).toBeInTheDocument();
    expect(here()).toBe('/segments?segment=g1');
    expect(screen.queryByRole('button', { name: 'Send' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByText('Ida Moe'));
    expect(here()).toBe('/customers?customer=c1');
  });

  it('say when nobody fits, and can be left', async () => {
    open(custom.segments!, 'segments?segment=g1', { ...segments, [page]: { ...two, items: [], total: 0 } });
    expect(await screen.findByText('Nobody fits these rules now.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send' })).not.toBeInTheDocument();
    await pick('Segment', 'Choose a segment');
    await waitFor(() => expect(here()).toBe('/segments'));
  });

  it('get a message after asking', async () => {
    expect(checkForm(offerSchema, { subject: '', text: '' }).errors).toEqual({ subject: 'Write a subject.', text: 'Write the message.' });
    let skipped = 1;
    const { api } = open(custom.segments!, 'segments?segment=g1', { ...segments, [page]: two, [`POST ${API}/segments/g1/message`]: () => ({ sent: 2 - skipped, skipped: skipped-- }) });
    await screen.findByText('Regulars: 2');
    const write = async (choice: string) => {
      type(/^Subject/, 'Diwali');
      type(/^Message\s\*/, '20% off');
      await click('Send');
      await answer(choice);
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await write('Cancel');
    expect(api.to(`POST ${API}/segments/g1/message`)).toHaveLength(0);
    await write('Send');
    expect(await screen.findByText('Sent to 1. 1 get no offers or cannot be reached.')).toBeInTheDocument();
    await write('Send');
    expect(await screen.findByText('Sent to 2.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/segments/g1/message`)[0]!.body).toEqual({ subject: 'Diwali', text: '20% off' });
  });
});

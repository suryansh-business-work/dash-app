import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ChatDuty, HERE_MS } from './ChatDuty.tsx';
import { agent, API, stubEvents, stubSound } from './fixtures.ts';

const HERE = `POST ${API}/here`;
const later = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('Taking chats', () => {
  it('says every minute that the page is open, also after a word that was lost', async () => {
    vi.useFakeTimers();
    const api = mockApi({ [HERE]: { status: 500, body: { error: 'Down' } } });
    const page = renderPage(<ChatDuty />, { session: agent });
    await later(1);
    api.set(HERE, { takesChats: true });
    await later(HERE_MS * 2);
    expect(api.to(HERE)).toHaveLength(3);
    page.unmount();
    await later(HERE_MS * 2);
    expect(api.to(HERE)).toHaveLength(3);
  });

  it('says it once for someone who takes no chats', async () => {
    vi.useFakeTimers();
    const api = mockApi({ [HERE]: { takesChats: false } });
    renderPage(<ChatDuty />, { session: agent });
    await later(HERE_MS * 3);
    expect(api.to(HERE)).toHaveLength(1);
  });

  it('tells and plays it when a chat is given to you', async () => {
    const send = stubEvents();
    const sound = stubSound();
    mockApi({ [HERE]: { takesChats: true } });
    renderPage(<ChatDuty />, { session: agent });
    await act(async () => undefined);
    send('support.chat-assigned', { chat: 'c1', chatNo: 'CH-1', visitor: 'Asha' });
    expect(await screen.findByText('Chat CH-1 from Asha is yours to answer.')).toBeInTheDocument();
    expect(sound.count).toBe(1);
  });
});

import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { browserFetcher, SduiScreen } from './render.tsx';
import { SCREENS, screenOf, show, showNode, type Answer } from './test/show.tsx';

const button = (label: string, ...onClick: object[]) => ({ type: 'button', label, onClick });
const toast = (text: string, tone: string) => ({ type: 'toast', text, tone });

afterEach(() => { vi.useRealTimers(); });

/** `window.location` with an `assign` that can be watched (jsdom's own cannot). */
function watchLocation(href: string) {
  const assign = vi.fn();
  vi.stubGlobal('location', { href, assign });
  return assign;
}

describe('opening screens', () => {
  it('tells the portal about each screen and goes on at the new one', async () => {
    const onScreen = vi.fn();
    const { open } = show('projects', {
      [`${SCREENS}/projects`]: screenOf({ type: 'textField', bind: 'q', label: 'Search' }, { q: 'first' }, {}, 'Projects'),
      [`${SCREENS}/project/1`]: screenOf({ type: 'textField', bind: 'q', label: 'Name' }, { q: 'second' }, {}, 'Website'),
    }, { onScreen });
    // Opening the page itself does not take the focus from the menu.
    expect(await screen.findByRole('group', { name: 'Projects' })).not.toHaveFocus();
    await userEvent.type(screen.getByLabelText('Search'), '!');
    expect(screen.getByLabelText('Search')).toHaveValue('first!');
    open('project/1');
    expect(screen.getByRole('progressbar', { name: 'Loading' })).toBeInTheDocument();
    expect(await screen.findByLabelText('Name')).toHaveValue('second');
    expect(screen.getByRole('group', { name: 'Website' })).toHaveFocus();
    expect(onScreen.mock.calls.map(([s]) => (s as { title: string }).title)).toEqual(['Projects', 'Website']);
  });

  it('ignores the answer for a screen that was left before it came', async () => {
    let late: (a: Answer) => void = () => {};
    const { open } = show('slow', {
      [`${SCREENS}/slow`]: () => new Promise<Answer>((done) => { late = done; }),
      [`${SCREENS}/next`]: screenOf({ type: 'text', text: 'Next' }),
    });
    open('next');
    await screen.findByText('Next');
    await act(async () => late({ data: screenOf({ type: 'text', text: 'Slow' }) }));
    expect(screen.getByText('Next')).toBeInTheDocument();
    open('slow');
    open('next');
    await act(async () => late({ ok: false, status: 500, data: null }));
    expect(await screen.findByText('Next')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('says what went wrong in plain words and can try again', async () => {
    const answers: Array<() => Answer> = [
      () => { throw new TypeError('Failed to fetch'); },
      () => ({ data: { schema: 99 } }),
      () => ({ data: { schema: 1, id: 's', title: 'S', root: { type: 'text', text: 'Back again' } } }),
    ];
    show('s', { [`${SCREENS}/s`]: () => answers.shift()!() });
    expect(await screen.findByRole('alert')).toHaveTextContent('You seem to be offline. Try again.');
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('This page could not be read.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Back again')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('keeps what was typed, and the focus, when a reload brings new content', async () => {
    let n = 0;
    show('s', { [`${SCREENS}/s`]: () => ({ data: screenOf({ type: 'column', children: [{ type: 'textField', bind: 'note', label: 'Note' }, { type: 'text', text: `Version ${++n}` }, button('Reload', { type: 'reload' })] }, { note: '' }) }) });
    await userEvent.type(await screen.findByLabelText('Note'), 'draft');
    await userEvent.click(screen.getByRole('button', { name: 'Reload' }));
    expect(await screen.findByText('Version 2')).toBeInTheDocument();
    expect(screen.getByLabelText('Note')).toHaveValue('draft');
    expect(screen.getByRole('button', { name: 'Reload' })).toHaveFocus();
  });

  it('loads itself again as often as it says, unless nobody sees it', async () => {
    vi.useFakeTimers();
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    let n = 0;
    const { fetcher } = show('s', {
      [`${SCREENS}/s`]: () => (++n === 2 ? { ok: false, status: 500, data: null } : { data: { ...(screenOf({ type: 'text', text: `Version ${n}` }) as object), refresh: 15 } }),
    });
    const after = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
    await after(0);
    expect(screen.getByText('Version 1')).toBeInTheDocument();
    // One that fails changes nothing; the next one brings the news.
    await after(15_000);
    expect(screen.getByText('Version 1')).toBeInTheDocument();
    await after(15_000);
    expect(screen.getByText('Version 3')).toBeInTheDocument();
    hidden.mockReturnValue(true);
    await after(60_000);
    expect(fetcher).toHaveBeenCalledTimes(3);
    hidden.mockRestore();
  });

  it('works without live updates or a screen listener', async () => {
    const fetcher = async () => ({ ok: true, status: 200, data: { schema: 1, id: 'r', title: 'R', root: { type: 'text', text: 'Bare' } } });
    render(<SduiScreen screensUrl="/s" route="r" fetcher={fetcher} navigate={() => {}} />);
    expect(await screen.findByText('Bare')).toBeInTheDocument();
  });
});

describe('server signals', () => {
  it('runs the handlers of the open screen, and stops asking when it closes', async () => {
    let answer: (a: Answer) => void = () => {};
    const { view, fetcher } = show('s', {
      [`${SCREENS}/s`]: screenOf({ type: 'text', text: 'Ready' }, {}, { 'invoice.*': [toast('An invoice changed', 'info')] }),
      '/signals': (_m: string, _b: unknown, url: string) => (url.includes('after') ? new Promise<Answer>((done) => { answer = done; }) : { data: { cursor: '1', items: [] } }),
    }, { signalsUrl: '/signals' });
    await screen.findByText('Ready');
    await waitFor(() => expect(fetcher).toHaveBeenCalledWith('GET', '/signals?after=1&wait=25', undefined));
    await act(async () => answer({ data: { cursor: '2', items: [{ name: 'invoice.paid' }] } }));
    expect(await screen.findByText('An invoice changed')).toBeInTheDocument();
    await waitFor(() => expect(fetcher).toHaveBeenCalledWith('GET', '/signals?after=2&wait=25', undefined));
    view.unmount();
    const before = fetcher.mock.calls.length;
    await act(async () => answer({ data: { cursor: '3', items: [] } }));
    expect(fetcher.mock.calls).toHaveLength(before);
  });
});

describe('what actions do to the page', () => {
  it('asks first, names the question and gives the focus back', async () => {
    const { fetcher } = showNode(button('Close ticket', { type: 'confirm', title: 'Close this ticket?', text: 'You can reopen it later.', confirmLabel: 'Close it', then: [{ type: 'request', method: 'POST', url: '/api/close' }] }), {}, { 'POST /api/close': { ok: true } });
    const posts = () => fetcher.mock.calls.filter(([m]) => m === 'POST').length;
    const open = await screen.findByRole('button', { name: 'Close ticket' });
    act(() => open.focus());
    await userEvent.keyboard('{Enter}');
    expect(await screen.findByRole('dialog', { name: 'Close this ticket?' })).toHaveAccessibleDescription('You can reopen it later.');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(open).toHaveFocus();
    await userEvent.click(open);
    await userEvent.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(posts()).toBe(0);
    await userEvent.click(open);
    await userEvent.click(screen.getByRole('button', { name: 'Close it' }));
    await waitFor(() => expect(posts()).toBe(1));
  });

  it('asks without an explanation too', async () => {
    showNode(button('Reject', { type: 'confirm', title: 'Reject?', confirmLabel: 'Reject', then: [] }));
    await userEvent.click(await screen.findByRole('button', { name: 'Reject' }));
    expect(await screen.findByRole('dialog', { name: 'Reject?' })).not.toHaveAttribute('aria-describedby');
  });

  it('keeps a message while the person works on, until it is closed or its time is over', async () => {
    showNode({ type: 'column', children: [button('Good', toast('Saved', 'success')), button('Bad', toast('Not saved', 'error')), button('Plain', toast('Noted', 'neutral'))] });
    await userEvent.click(await screen.findByRole('button', { name: 'Good' }));
    expect(screen.getByRole('alert')).toHaveClass('MuiAlert-colorSuccess');
    await userEvent.click(document.body);
    expect(screen.getByRole('alert')).toHaveTextContent('Saved');
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Plain' }));
    expect(screen.getByRole('alert')).toHaveClass('MuiAlert-colorInfo');

    vi.useFakeTimers();
    const press = (name: string) => act(async () => screen.getByRole('button', { name }).click());
    await press('Good');
    expect(screen.getByRole('alert')).toHaveTextContent('Saved');
    await act(() => vi.advanceTimersByTimeAsync(5100));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    // An error stays longer: there is more to read.
    await press('Bad');
    await act(() => vi.advanceTimersByTimeAsync(5100));
    expect(screen.getByRole('alert')).toHaveTextContent('Not saved');
    await act(() => vi.advanceTimersByTimeAsync(5000));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('goes back and switches the organization as the portal says', async () => {
    const back = vi.fn();
    const switchOrg = vi.fn();
    showNode({ type: 'row', children: [button('Back', { type: 'back' }), button('Beta', { type: 'switchOrg', org: 'beta' })] }, {}, {}, { back, switchOrg });
    await userEvent.click(await screen.findByRole('button', { name: 'Back' }));
    await userEvent.click(screen.getByRole('button', { name: 'Beta' }));
    expect(back).toHaveBeenCalledTimes(1);
    expect(switchOrg).toHaveBeenCalledWith('beta');
  });

  it('uses the browser\'s own back, and stays in the organization, when the portal says nothing', async () => {
    const back = vi.spyOn(window.history, 'back').mockReturnValue();
    showNode({ type: 'row', children: [button('Back', { type: 'switchOrg', org: 'beta' }, { type: 'back' })] });
    await userEvent.click(await screen.findByRole('button', { name: 'Back' }));
    expect(back).toHaveBeenCalledTimes(1);
  });

  it('opens a payment page in the same tab, and only a secure address', async () => {
    showNode({ type: 'row', children: [button('Pay', { type: 'openUrl', url: 'https://pay.example/1' }), button('Odd', { type: 'openUrl', url: 'javascript:alert(1)' })] });
    await screen.findByRole('button', { name: 'Pay' });
    const assign = watchLocation('https://client.example/');
    await userEvent.click(screen.getByRole('button', { name: 'Odd' }));
    expect(assign).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole('button', { name: 'Pay' }));
    expect(assign).toHaveBeenCalledWith('https://pay.example/1');
  });
});

describe('sharing', () => {
  const press = async (url: string) => {
    showNode({ type: 'row', children: [button('Share', { type: 'share', text: 'Green tea', url })] });
    await userEvent.click(await screen.findByRole('button', { name: 'Share' }));
  };
  const sheet = (share: unknown, writeText: unknown = vi.fn()) => vi.stubGlobal('navigator', { ...window.navigator, userAgent: '', share, clipboard: { writeText } });
  afterEach(() => vi.unstubAllGlobals());

  it('opens the sheet of the browser with the full address', async () => {
    const share = vi.fn(async () => {});
    sheet(share);
    await press('/shop/acme/p/tea');
    expect(share).toHaveBeenCalledWith({ text: 'Green tea', url: `${window.location.origin}/shop/acme/p/tea` });
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('copies the address where there is no sheet', async () => {
    const copy = vi.fn(async () => {});
    sheet(undefined, copy);
    await press('https://acme.in/tea');
    expect(await screen.findByText('Link copied')).toBeInTheDocument();
    expect(copy).toHaveBeenCalledWith('Green tea\nhttps://acme.in/tea');
  });

  it('says so when it did not work, but not when the person closed the sheet', async () => {
    const share = vi.fn().mockRejectedValueOnce(new DOMException('', 'AbortError')).mockRejectedValueOnce(new Error('No'));
    sheet(share);
    await press('/p');
    expect(screen.queryByRole('alert')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Share' }));
    expect(await screen.findByText('This could not be shared. Try again.')).toBeInTheDocument();
  });

  it('shares no address that is not a secure page', async () => {
    const share = vi.fn();
    sheet(share);
    await press('javascript:alert(1)');
    expect(share).not.toHaveBeenCalled();
  });
});

describe('the fetcher of a portal', () => {
  const answer = (body: string | null, status = 200) => {
    const fetch = vi.fn(async (_url: string, _init: RequestInit) => new Response(body, { status }));
    vi.stubGlobal('fetch', fetch);
    return fetch;
  };

  it('reads JSON with the session cookie', async () => {
    const fetch = answer('{"a":1}');
    expect(await browserFetcher('GET', '/api/x', undefined)).toEqual({ ok: true, status: 200, data: { a: 1 } });
    expect(fetch).toHaveBeenCalledWith('/api/x', { method: 'GET', headers: { accept: 'application/json' }, credentials: 'same-origin', body: undefined });
  });

  it('marks writes as its own and sends their body as JSON', async () => {
    const fetch = answer(null, 204);
    expect(await browserFetcher('POST', '/api/x', { name: 'Site' })).toEqual({ ok: true, status: 204, data: null });
    expect(fetch.mock.calls[0]![1]).toMatchObject({ method: 'POST', headers: { 'x-portal-request': '1', 'content-type': 'application/json' }, body: '{"name":"Site"}' });
  });

  it('survives an answer that is empty or not JSON', async () => {
    answer('');
    expect((await browserFetcher('GET', '/api/x', undefined)).data).toBeNull();
    answer('<h1>Bad gateway</h1>', 502);
    expect(await browserFetcher('GET', '/api/x', undefined)).toEqual({ ok: false, status: 502, data: null });
  });

  it('sends a person whose session ended to the sign-in, and back here afterwards', async () => {
    const assign = watchLocation('https://client.example/o/acme/payments');
    answer('{"login":"https://accounts.example/login"}', 401);
    expect((await browserFetcher('GET', '/api/x', undefined)).ok).toBe(false);
    expect(assign).toHaveBeenCalledWith(`https://accounts.example/login?return=${encodeURIComponent('https://client.example/o/acme/payments')}`);
    answer('{"error":"No"}', 401);
    await browserFetcher('GET', '/api/x', undefined);
    expect(assign).toHaveBeenCalledTimes(1);
  });
});

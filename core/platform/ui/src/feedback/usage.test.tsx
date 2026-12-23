import { render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { kindOf, labelOf, picture, Recorder, sessionId, type Step, useUsage } from './usage.ts';

const server = vi.fn((_path: string, _init: RequestInit) => Promise.resolve(new Response(null, { status: 202 })));
const sent = () => server.mock.calls.map(([path, init]) => ({ path, ...(JSON.parse(String(init.body)) as { session: string; steps: Step[] }) }));
const App = ({ to }: Readonly<{ to?: string }>) => {
  useUsage(to);
  return (
    <main>
      <h1>Deals</h1>
      <button type="button">Save</button>
      <input aria-label="Email" defaultValue="asha@acme.com" />
      <div data-private><p>Asha Rao</p></div>
    </main>
  );
};
const sized = (el: Element, w = 100, h = 20) => vi.spyOn(el, 'getBoundingClientRect').mockReturnValue({ left: 10, top: 5, width: w, height: h } as DOMRect);

beforeEach(() => {
  server.mockClear();
  vi.stubGlobal('fetch', server);
  sessionStorage.clear();
  window.history.pushState({}, '', '/o/acme/deals/66f1');
});
afterEach(() => {
  vi.useRealTimers();
  window.history.pushState({}, '', '/');
  document.body.innerHTML = '';
});

describe('usage', () => {
  it('names elements without what was typed or kept private', () => {
    document.body.innerHTML = `
      <a href="/x">Open</a><input placeholder="Search" value="secret"><input name="q"><input><select></select>
      <h2>Title</h2><img alt=""><div role="tab">Tab</div><button data-track="buy">Buy now</button><p>Write to asha@acme.com</p>
      <div data-private><span>Hidden</span></div><p>  </p>`;
    const [a, search, named, bare, select, h2, img, tab, buy, p, hidden] = Array.from(document.body.querySelectorAll('a, input, select, h2, img, div[role], button, p, span'));
    expect([a, search, named, bare, select, h2, img, tab, buy, p].map((e) => kindOf(e!))).toEqual(['link', 'field', 'field', 'field', 'field', 'heading', 'image', 'button', 'button', 'text']);
    expect([a, search, named, bare, buy, p, hidden].map((e) => labelOf(e!))).toEqual(['Open', 'Search', 'q', '', 'buy', 'Write to [email]', '•••']);
    const empty = document.createElement('p');
    Object.defineProperty(empty, 'textContent', { value: null });
    expect(labelOf(empty)).toBe('');
  });

  it('draws the page as boxes, leaving out what has no size and text around a box', () => {
    document.body.innerHTML = '<p>Outer <button>In</button></p><h1>Head</h1><td>Cell</td>';
    const [p, button, h1] = Array.from(document.body.querySelectorAll('p, button, h1'));
    sized(p!);
    sized(button!, 40, 20);
    sized(h1!, 1, 1);
    expect(picture()).toEqual([[10, 5, 40, 20, 'button', 'In']]);
    document.body.innerHTML = '<li>x</li>'.repeat(205);
    for (const li of Array.from(document.body.querySelectorAll('li'))) sized(li);
    expect(picture()).toHaveLength(200);
  });

  it('keeps one visit per tab', () => {
    const first = sessionId();
    expect(sessionId()).toBe(first);
    expect(first).toMatch(/^[a-z0-9]+$/);
  });

  it('collects steps, few moves and scrolls, and sends them at once when there are many', () => {
    let at = 1000;
    const r = new Recorder('usage', () => at);
    expect(r.look()).toBe(true);
    expect(r.look()).toBe(false);
    r.click(new MouseEvent('click'));
    const button = document.createElement('button');
    button.textContent = 'Save';
    document.body.append(button);
    button.addEventListener('click', (e) => r.click(e));
    button.click();
    r.move(new MouseEvent('mousemove'));
    r.move(new MouseEvent('mousemove'));
    r.scroll();
    r.scroll();
    at += 1000;
    r.move(new MouseEvent('mousemove'));
    r.scroll();
    r.changed(new Event('change'));
    const field = document.createElement('input');
    field.setAttribute('aria-label', 'Amount');
    field.addEventListener('change', (e) => r.changed(e));
    field.dispatchEvent(new Event('change'));
    expect(r.steps.map((s) => s.k)).toEqual(['view', 'frame', 'click', 'click', 'move', 'scroll', 'move', 'scroll', 'input']);
    expect(r.steps[0]).toMatchObject({ page: '/o/:org/deals/:id', t: 1000 });
    expect(r.steps[2]).toMatchObject({ label: '', kind: '' });
    expect(r.steps[3]).toMatchObject({ label: 'Save', kind: 'button' });
    expect(r.steps[8]).toMatchObject({ label: 'Amount' });
    for (let n = 0; n < 300; n++) r.add({ k: 'move' });
    expect(server).toHaveBeenCalledTimes(1);
    expect(sent()[0]).toMatchObject({ path: '/api/o/acme/usage' });
    expect(sent()[0]!.steps).toHaveLength(300);
    expect(r.steps).toHaveLength(9);
  });

  it('names a click on something plain by what it is', () => {
    const r = new Recorder('usage', () => 1000);
    const box = document.createElement('section');
    document.body.append(box);
    box.addEventListener('click', (e) => r.click(e));
    box.click();
    expect(r.steps.at(-1)).toMatchObject({ k: 'click' });
  });

  it('sends nothing outside an organization, nor nothing at all', () => {
    const r = new Recorder('usage');
    r.flush();
    window.history.pushState({}, '', '/');
    r.add({ k: 'move' });
    r.flush();
    expect(server).not.toHaveBeenCalled();
    expect(r.steps).toEqual([]);
  });

  it('records while the app is open, and sends the rest when it closes or the page is left', async () => {
    vi.useFakeTimers();
    server.mockImplementationOnce(() => Promise.reject(new Error('Offline')));
    const view = render(<App to="usage" />);
    vi.advanceTimersByTime(1000);
    document.querySelector('button')!.click();
    document.dispatchEvent(new MouseEvent('mousemove'));
    window.dispatchEvent(new Event('scroll'));
    document.querySelector('input')!.dispatchEvent(new Event('change', { bubbles: true }));
    vi.advanceTimersByTime(10_000);
    await Promise.resolve();
    expect(sent()[0]!.steps.map((s) => s.k)).toEqual(['view', 'frame', 'click', 'move', 'scroll', 'input']);
    expect(JSON.stringify(sent())).not.toContain('asha@');
    document.querySelector('button')!.click();
    window.dispatchEvent(new Event('pagehide'));
    expect(server).toHaveBeenCalledTimes(2);
    document.querySelector('button')!.click();
    view.unmount();
    expect(server).toHaveBeenCalledTimes(3);
    document.dispatchEvent(new MouseEvent('click'));
    vi.advanceTimersByTime(20_000);
    expect(server).toHaveBeenCalledTimes(3);
  });

  it('stays off without an address', () => {
    vi.useFakeTimers();
    render(<App />);
    vi.advanceTimersByTime(20_000);
    document.querySelector('button')!.click();
    expect(server).not.toHaveBeenCalled();
  });
});

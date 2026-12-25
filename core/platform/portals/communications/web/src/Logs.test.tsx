import { dates, type PortalRecord } from '@dashapp/platform-ui';
import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { transcriptLines } from './CallDetail.tsx';
import { statusTone } from './common.tsx';
import type { Delivery } from './deskApi.ts';
import { API, definition, M, member, page } from './fixtures.ts';
import { CallEvents, Calls, EmailLogs, OtpLogs, SlackLogs, WhatsappLogs } from './Logs.tsx';
import { retryLine, windowDays } from './LogTable.tsx';
import { EmailBody, MessageDetail } from './MessageDetail.tsx';
import { buttonsOf, fillText, formatted, safeUrl, WhatsappBubble } from './WhatsappBubble.tsx';

const admin = sessionAs('communications', 'admin');
const logs = (items: PortalRecord[], counts: Record<string, number> = {}) => ({ items, total: items.length, page: 1, pageSize: 25, counts });
const sent = record({ recipient: 'ravi@acme.com', channel: 'email', subject: 'Welcome, Ravi', template: 'welcome', status: 'sent', category: 'utility', origin: 'manual', body: '<p>Hi Ravi</p>', variables: '{"name":"Ravi"}', cost: 1.5 }, { id: 'm1' });
const failed = record({ recipient: 'gone@acme.com', channel: 'email', subject: 'Welcome, Gone', status: 'failed', category: 'utility', error: '550 No such user' }, { id: 'm2' });
const delivery = (message: PortalRecord, more: Partial<Delivery> = {}): Delivery => ({
  timeline: [{ state: 'created', label: 'Created', at: '2026-12-10T10:00:00Z', detail: '' }, { state: 'sent', label: 'Sent', at: null, detail: 'Handed to the provider' }], failure: null, retryBlock: null, message, ...more,
});
const broken = delivery(failed, { timeline: [{ state: 'failed', label: 'Failed', at: null, detail: '550 No such user' }], failure: { code: 'no-mailbox', title: 'The mailbox does not exist', advice: 'Ask for the right address.' } });
const MESSAGES = `GET ${API}/logs/messages`;
const base = { [MESSAGES]: logs([sent, failed], { sent: 1, failed: 1 }), [`GET ${API}/messages/m1/delivery`]: delivery(sent), [`GET ${API}/messages/m2/delivery`]: broken };
const show = (ui: React.ReactElement, session = member) => renderPage(ui, { definition, session });

/** Toasts show one after another. */
const closeToast = () => userEvent.click(within(screen.getByRole('status')).getByRole('button', { name: 'Close' }));

beforeEach(() => localStorage.clear());

describe('Email logs', () => {
  it('asks for emails only, newest first, with the count of each status, and narrows by status, category and time', async () => {
    const api = mockApi(base);
    show(<EmailLogs title="Email logs" />);
    const table = await screen.findByRole('table', { name: 'Emails' });
    expect(await within(table).findByText('Welcome, Ravi')).toBeInTheDocument();
    const first = api.to(MESSAGES)[0]!.query;
    expect([first.get('f.channel'), first.get('sort'), first.get('dir'), first.get('from')]).toEqual(['email', 'createdAt', 'desc', null]);
    expect(screen.getByRole('tab', { name: 'All (2)' })).toBeInTheDocument();
    const last = () => api.to(MESSAGES).at(-1)!.query;
    await userEvent.click(screen.getByRole('tab', { name: 'Failed (1)' }));
    await waitFor(() => expect(last().get('f.status')).toBe('failed'));
    await userEvent.click(screen.getByRole('combobox', { name: 'Category' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Marketing' }));
    await waitFor(() => expect(last().get('f.category')).toBe('marketing'));
    await userEvent.click(screen.getByRole('button', { name: '7 days' }));
    const today = dates.todayKey();
    await waitFor(() => expect(last().get('from')).toBe(new Date(`${dates.addDays(today, -6)}T00:00:00`).toISOString()));
    expect(last().get('to')).toBe(new Date(`${dates.addDays(today, 1)}T00:00:00`).toISOString());
    // Pressing the chosen window again keeps it.
    await userEvent.click(screen.getByRole('button', { name: '7 days' }));
    await userEvent.click(screen.getByRole('button', { name: 'Choose dates' }));
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-12-05' } });
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '2026-12-01' } });
    expect(await screen.findByText('The first day comes after the last, so nothing can match.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '' } });
    await waitFor(() => expect(last().get('to')).toBeNull());
    expect(last().get('from')).toBe(new Date('2026-12-05T00:00:00').toISOString());
    expect(screen.queryByRole('button', { name: 'Delete old rows' })).not.toBeInTheDocument();
  });

  it('opens a message with its steps, values, cost and the email as it looks or as HTML', async () => {
    mockApi(base);
    show(<EmailLogs title="Email logs" />);
    await userEvent.click(await screen.findByText('Welcome, Ravi'));
    const panel = await screen.findByRole('dialog');
    const steps = await within(panel).findByRole('list', { name: 'Timeline' });
    expect(within(steps).getAllByRole('listitem').map((l) => l.textContent)).toEqual([expect.stringContaining('Created'), 'SentHanded to the provider']);
    expect(within(panel).getByText(/^Cost: /)).toBeInTheDocument();
    expect(within(panel).queryByRole('button', { name: 'Queue again' })).not.toBeInTheDocument();
    expect(within(panel).getByTitle('Email preview').getAttribute('srcdoc')).toContain('<p>Hi Ravi</p>');
    await userEvent.click(within(panel).getByRole('tab', { name: 'HTML' }));
    expect(within(panel).getByLabelText('HTML', { selector: 'pre' })).toHaveTextContent('<p>Hi Ravi</p>');
    await userEvent.click(within(panel).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says how long an email took to go out', async () => {
    const api = mockApi({ ...base, [`GET ${API}/messages/m1/delivery`]: delivery(sent, { tookMs: 400 }), [`GET ${API}/messages/m2/delivery`]: delivery(failed, { tookMs: 125_000 }) });
    renderPage(<MessageDetail record={sent} onChanged={() => undefined} />, { definition, session: member });
    expect(await screen.findByText('Went out in less than a second')).toBeInTheDocument();
    expect(api.to(`GET ${API}/messages/m1/delivery`)).toHaveLength(1);
    renderPage(<MessageDetail record={failed} onChanged={() => undefined} />, { definition, session: member });
    expect(await screen.findByText('Went out after 2m 05s')).toBeInTheDocument();
  });

  it('copies the HTML, or says when the browser refuses', async () => {
    const user = userEvent.setup();
    show(<EmailBody html="<p>Hi</p>" />);
    const write = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValueOnce(undefined);
    await user.click(screen.getByRole('button', { name: 'Copy HTML' }));
    expect(write).toHaveBeenCalledWith('<p>Hi</p>');
    expect(await screen.findByText('HTML copied.')).toBeInTheDocument();
    await closeToast();
    write.mockRejectedValueOnce(new Error('denied'));
    await user.click(screen.getByRole('button', { name: 'Copy HTML' }));
    expect(await screen.findByText(/did not allow copying/)).toBeInTheDocument();
  });

  it('explains a failure and queues the message again', async () => {
    const api = mockApi({ ...base, [`POST ${API}/messages/retry`]: { queued: 0, held: 0, refused: 1, items: [{ id: 'm2', status: 'failed', reason: 'This address opted out.' }] } });
    show(<EmailLogs title="Email logs" />);
    await userEvent.click(await screen.findByText('Welcome, Gone'));
    const panel = await screen.findByRole('dialog');
    expect(await within(panel).findByText('The mailbox does not exist')).toBeInTheDocument();
    expect(within(panel).getByText('Ask for the right address.')).toBeInTheDocument();
    const again = within(panel).getByRole('button', { name: 'Queue again' });
    await userEvent.click(again);
    expect(await within(panel).findByText('This address opted out.')).toBeInTheDocument();
    api.set(`POST ${API}/messages/retry`, { status: 500, body: { error: 'The database is not answering.' } });
    await userEvent.click(again);
    expect(await within(panel).findByText('The database is not answering.')).toBeInTheDocument();
    api.set(`POST ${API}/messages/retry`, { queued: 1, held: 0, refused: 0, items: [{ id: 'm2', status: 'queued', reason: '' }] });
    const before = api.to(MESSAGES).length;
    await userEvent.click(again);
    expect(await screen.findByText('Queued again; Integrations sends it now.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(MESSAGES).length).toBeGreaterThan(before);
    expect(api.to(`POST ${API}/messages/retry`)[0]!.body).toEqual({ ids: ['m2'] });
  });

  it('says why one cannot go again, and when its steps do not load', async () => {
    const skipped = delivery(failed, { timeline: [{ state: 'skipped', label: 'Skipped', at: null, detail: '' }], failure: { code: 'opted-out', title: 'Opted out', advice: 'Nothing to do.' }, retryBlock: 'Nothing was rendered for this one.' });
    const api = mockApi({ [`GET ${API}/messages/m2/delivery`]: skipped });
    const view = show(<MessageDetail record={failed} onChanged={() => {}} />);
    expect(await screen.findByText('Nothing was rendered for this one.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Queue again' })).toBeDisabled();
    view.unmount();
    api.set(`GET ${API}/messages/m2/delivery`, { status: 404, body: { error: 'This message no longer exists.' } });
    show(<MessageDetail record={failed} onChanged={() => {}} />);
    expect(await screen.findByText('This message no longer exists.')).toBeInTheDocument();
  });

  it('queues and deletes many rows at once', async () => {
    const api = mockApi({
      ...base,
      [`POST ${API}/messages/retry`]: { queued: 1, held: 0, refused: 1, items: [{ id: 'm1', status: 'sent', reason: 'It went out already.' }, { id: 'm2', status: 'queued', reason: '' }] },
      [`POST ${API}/logs/messages/delete`]: { deleted: 1, kept: 1, remaining: 0 },
    });
    show(<EmailLogs title="Email logs" />, admin);
    await screen.findByText('Welcome, Ravi');
    const all = () => screen.getByRole('checkbox', { name: 'Select all rows on this page' });
    await userEvent.click(all());
    await userEvent.click(screen.getByRole('button', { name: 'Queue again' }));
    expect(await screen.findByText('1 queued again · 1 not sent: It went out already.')).toBeInTheDocument();
    await closeToast();
    if (!(all() as HTMLInputElement).checked) await userEvent.click(all());
    await userEvent.click(within(screen.getByRole('region', { name: 'Selection' })).getByRole('button', { name: 'Delete' }));
    const ask = await screen.findByRole('dialog');
    expect(ask).toHaveTextContent('Delete 2 rows of this log?');
    await userEvent.click(within(ask).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('1 deleted · 1 still on their way, kept')).toBeInTheDocument();
    expect(api.to(`POST ${API}/logs/messages/delete`)[0]!.body).toEqual({ ids: ['m1', 'm2'] });
  });

  it('says when nothing was queued or deleted', async () => {
    mockApi({ ...base, [`POST ${API}/logs/messages/delete`]: { deleted: 0, kept: 0, remaining: 0 }, [`POST ${API}/messages/retry`]: { queued: 0, held: 0, refused: 1, items: [] } });
    show(<EmailLogs title="Email logs" />, admin);
    await screen.findByText('Welcome, Ravi');
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select gone@acme.com' }));
    await userEvent.click(screen.getByRole('button', { name: 'Queue again' }));
    const toast = await screen.findByText('0 queued again · 1 not sent: refused');
    await userEvent.click(within(toast.closest('.MuiAlert-root') as HTMLElement).getByRole('button', { name: 'Close' }));
    if (!screen.queryByRole('region', { name: 'Selection' })) await userEvent.click(screen.getByRole('checkbox', { name: 'Select gone@acme.com' }));
    await userEvent.click(within(screen.getByRole('region', { name: 'Selection' })).getByRole('button', { name: 'Delete' }));
    const one = await screen.findByRole('dialog');
    expect(one).toHaveTextContent('Delete 1 row of this log?');
    await userEvent.click(within(one).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('0 deleted')).toBeInTheDocument();
  });

  it('clears old rows batch after batch, and stops when nothing more goes', async () => {
    const answers = [{ deleted: 200, kept: 0, remaining: 30 }, { deleted: 30, kept: 0, remaining: 0 }, { deleted: 0, kept: 5, remaining: 5 }];
    const api = mockApi({ ...base, [`POST ${API}/logs/messages/delete`]: () => answers.shift() });
    show(<EmailLogs title="Email logs" />, admin);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete old rows' }));
    let dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Older than' }));
    await userEvent.click(await screen.findByRole('option', { name: 'One year' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('230 rows deleted.')).toBeInTheDocument();
    await closeToast();
    const asked = api.to(`POST ${API}/logs/messages/delete`);
    expect(asked).toHaveLength(2);
    expect(asked[0]!.body).toMatchObject({ channel: 'email' });
    const age = Date.now() - new Date((asked[0]!.body as { before: string }).before).getTime();
    expect(Math.round(age / 86_400_000)).toBe(365);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete old rows' }));
    dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('0 rows deleted.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete old rows' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('WhatsApp logs', () => {
  const wa = record({ recipient: '+919876543210', channel: 'whatsapp', template: 'order_update', status: 'read', category: 'utility', body: 'Asha\n#42', variables: '{"1":"Asha","2":"#42"}' }, { id: 'w1' });
  const template = record({ name: 'order_update', channel: 'whatsapp', body: 'Hi {{1}}, order {{2}} left.', footerNote: 'Acme', header: 'text', headerText: 'Your order', buttons: '[{"text":"Track","kind":"url","value":"https://acme.com/t"}]' }, { id: 't1' });

  it('shows the message the person saw', async () => {
    const api = mockApi({ [MESSAGES]: logs([wa], { read: 1 }), [`GET ${API}/messages/w1/delivery`]: delivery(wa), [`GET ${M}/templates`]: page([template]) });
    show(<WhatsappLogs title="WhatsApp logs" />);
    await userEvent.click(await screen.findByText('+919876543210'));
    const bubble = await screen.findByRole('figure', { name: 'WhatsApp preview' });
    await waitFor(() => expect(bubble.isConnected ? bubble : screen.getByRole('figure')).toHaveTextContent('Your orderHi Asha, order #42 left.AcmeTrack'));
    const asked = api.to(`GET ${M}/templates`)[0]!.query;
    expect([asked.get('q'), asked.get('f.channel')]).toEqual(['order_update', 'whatsapp']);
  });

  it('falls back to the values when the template is gone, and to a plain template', async () => {
    const api = mockApi({ [`GET ${API}/messages/w1/delivery`]: delivery(wa), [`GET ${M}/templates`]: page([]) });
    const view = show(<MessageDetail record={wa} onChanged={() => {}} />);
    expect(await screen.findByRole('figure')).toHaveTextContent('Asha #42');
    view.unmount();
    api.set(`GET ${M}/templates`, page([record({ name: 'order_update', body: 'Left: {{2}}' }, { id: 't1' })]));
    show(<MessageDetail record={wa} onChanged={() => {}} />);
    expect(await screen.findByText('Left: #42')).toBeInTheDocument();
  });

  it('never looks for a template without a name', async () => {
    const raw = record({ ...wa.values, template: '' }, { id: 'w1' });
    const api = mockApi({ [`GET ${API}/messages/w1/delivery`]: delivery(raw) });
    show(<MessageDetail record={raw} onChanged={() => {}} />);
    expect(await screen.findByRole('figure')).toBeInTheDocument();
    expect(api.to(`GET ${M}/templates`)).toHaveLength(0);
  });
});

describe('the WhatsApp bubble', () => {
  it('writes bold, italic, struck and code as WhatsApp does', () => {
    const { container } = show(<p>{formatted('*Big* _news_ ~old~ ```code``` end')}</p>);
    expect(container.querySelector('p')!.innerHTML).toBe('<strong>Big</strong> <em>news</em> <s>old</s> <code>code</code> end');
  });

  it('shows each kind of header and button, and opens only web addresses', () => {
    const view = show(<WhatsappBubble mode="dark" body="Hi" header={{ kind: 'image', text: '', url: 'https://acme.com/a.png' }} buttons={[{ text: 'Call', kind: 'phone', value: '+91 98' }, { text: 'Bad', kind: 'url', value: 'javascript:alert(1)' }, { text: 'Yes', kind: 'reply', value: '' }]} />);
    expect(screen.getByRole('img', { name: 'Header' })).toHaveAttribute('src', 'https://acme.com/a.png');
    expect(screen.getByText('Call (+91 98)')).toBeInTheDocument();
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    view.unmount();
    for (const [header, text] of [
      [{ kind: 'image', text: '', url: 'nothing' }, 'Add the image address to see it here'],
      [{ kind: 'document', text: 'Invoice.pdf', url: '' }, 'Invoice.pdf'],
      [{ kind: 'document', text: '', url: '' }, 'Document'],
    ] as const) {
      const v = show(<WhatsappBubble body="Hi" header={header} />);
      expect(screen.getByText(text)).toBeInTheDocument();
      v.unmount();
    }
    const video = show(<WhatsappBubble body="Hi" header={{ kind: 'video', text: '', url: 'https://acme.com/a.mp4' }} />);
    expect(screen.getByLabelText('Header video')).toBeInTheDocument();
    video.unmount();
    show(<WhatsappBubble body="Hi" header={{ kind: 'text', text: '', url: '' }} />);
    expect(screen.getByRole('figure')).toHaveTextContent(/^Hi$/);
  });

  it('reads buttons, fills values and checks addresses', () => {
    expect(buttonsOf('[{"text":"A","kind":"reply","value":""},{"x":1},null]')).toHaveLength(1);
    expect([buttonsOf(''), buttonsOf(undefined), buttonsOf('{}'), buttonsOf('[oops')]).toEqual([[], [], [], []]);
    expect(fillText('{{1}} and {{ 2 }}', { 1: 'A' })).toBe('A and {{ 2 }}');
    expect([safeUrl('http://a.co'), safeUrl('ftp://a')]).toEqual(['http://a.co', null]);
  });
});

describe('Slack, sign-in code and call logs', () => {
  it('sums up where Slack messages came from', async () => {
    mockApi({
      [`GET ${API}/slack/summary`]: { total: 3, sent: 3, failed: 0, waiting: 0, by_origin: [{ key: 'support', count: 2 }, { key: 'nightly', count: 1 }] },
      [`GET ${API}/logs/slack-messages`]: logs([record({ title: 'New ticket', channel: 'support', origin: 'support', status: 'sent' }, { id: 's1' })]),
    });
    show(<SlackLogs title="Slack logs" />);
    const origins = await screen.findByRole('list', { name: 'Where messages came from' });
    expect(origins).toHaveTextContent('Support2nightly1');
    expect(screen.getByRole('link', { name: 'Change where alerts go' })).toHaveAttribute('href', '/o/acme/slack');
    await userEvent.click(await screen.findByText('New ticket'));
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
  });

  it('shows sign-in codes without the code', async () => {
    const api = mockApi({ [`GET ${API}/logs/otp-logs`]: logs([record({ purpose: 'Sign in', status: 'sent' }, { id: 'o1' })]) });
    const view = show(<OtpLogs title="OTP logs" />);
    expect(await screen.findByRole('row', { name: 'Open o1' })).toBeInTheDocument();
    view.unmount();
    api.calls.length = 0;
    api.set(`GET ${API}/logs/otp-logs`, logs([]));
    show(<OtpLogs title="OTP logs" />);
    expect(await screen.findByText('No code was asked for yet.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/logs/otp-logs`)).toHaveLength(1);
  });

  it('filters calls by carrier and by number', async () => {
    const provider = { calls: 1, answered: 1, failed: 0, ai_calls: 0, talk_seconds: 1, cost: 0, currency: '', costed_calls: 0, avg_cost_per_call: null };
    const api = mockApi({
      [`GET ${API}/calls/stats`]: { days: 366, from: '', to: '', providers: [{ provider: 'exotel', ...provider }, { provider: '', ...provider }], aiLatency: { turns: 0 } },
      [`GET ${API}/logs/calls`]: logs([]),
    });
    show(<Calls title="All calls" />);
    await userEvent.click(await screen.findByRole('combobox', { name: 'Carrier' }));
    await userEvent.click(await screen.findByRole('option', { name: 'exotel' }));
    await waitFor(() => expect(api.to(`GET ${API}/logs/calls`).at(-1)!.query.get('eq.provider')).toBe('exotel'));
    expect(screen.queryAllByRole('option', { name: '' })).toHaveLength(0);
    await userEvent.type(screen.getByLabelText('Their number'), '+91 98765-43210');
    await userEvent.type(screen.getByLabelText('Calling from'), '+91 22');
    await waitFor(() => expect(Object.fromEntries(api.to(`GET ${API}/logs/calls`).at(-1)!.query)).toMatchObject({ 'eq.phone': '+919876543210', 'eq.fromNumber': '+9122', 'eq.provider': 'exotel' }));
  });

  it('opens a call with its recording, transcript and events', async () => {
    const call = record({ contact: 'Ravi', phone: '+9198', direction: 'outbound', provider: 'exotel', status: 'completed', recordingUrl: 'https://files.acme.com/c1.mp3', transcript: 'Agent: Hello\nRavi: Hi, my order?\nit is late', durationSeconds: 65, cost: 2, costCurrency: 'inr' }, { id: 'c1' });
    mockApi({
      [`GET ${API}/logs/calls`]: logs([call], { completed: 1 }), [`GET ${M}/calls/c1`]: call,
      [`GET ${M}/call-events`]: page([record({ message: 'AI answered', level: 'info', totalMs: 900 }, { id: 'e1' }), record({ message: 'Line dropped', level: 'error' }, { id: 'e2' }), record({ message: 'Workflow “Follow up” finished (2 steps)', level: 'info', kind: 'workflow' }, { id: 'e3' })]),
    });
    show(<Calls title="All calls" />);
    await userEvent.click(await screen.findByText('Ravi'));
    const panel = await screen.findByRole('dialog');
    expect(await within(panel).findByText('Workflow “Follow up” finished (2 steps)')).toBeInTheDocument();
    expect(within(panel).getAllByText(/Workflow step/)).toHaveLength(1);
    expect(within(panel).getByLabelText('Recording')).toHaveAttribute('src', 'https://files.acme.com/c1.mp3');
    expect(within(panel).getByText(/Lasted 1m 05s · Cost/)).toBeInTheDocument();
    expect(await within(panel).findByText('AI answered')).toBeInTheDocument();
    expect(within(panel).getByText(/answered in 900 ms/)).toBeInTheDocument();
    const chat = within(panel).getByRole('log', { name: 'Transcript' });
    expect(chat).toHaveTextContent('AgentHelloRaviHi, my order? it is late');
    await userEvent.type(within(panel).getByLabelText('Search the transcript'), 'late');
    expect(chat).not.toHaveTextContent('Hello');
    await userEvent.type(within(panel).getByLabelText('Search the transcript'), 'zzz');
    expect(within(panel).getByText('Nobody said that.')).toBeInTheDocument();
  });

  it('keeps a running call up to date, and says what is missing', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { CallDetail } = await import('./CallDetail.tsx');
      const live = record({ status: 'in-progress' }, { id: 'c2' });
      const api = mockApi({ [`GET ${M}/calls/c2`]: live, [`GET ${M}/call-events`]: page([]) });
      show(<CallDetail record={live} />);
      expect(await screen.findByText('Going on now; this updates by itself.')).toBeInTheDocument();
      expect(screen.getByText('The transcript appears when the carrier sends it.')).toBeInTheDocument();
      expect(await screen.findByText('Nothing was logged for this call.')).toBeInTheDocument();
      api.set(`GET ${M}/calls/c2`, record({ status: 'failed', error: 'The line dropped.' }, { id: 'c2' }));
      api.set(`GET ${M}/call-events`, { status: 500, body: { error: 'down' } });
      await act(() => vi.advanceTimersByTimeAsync(5100));
      expect(await screen.findByText('The line dropped.')).toBeInTheDocument();
      expect(await screen.findByText('down')).toBeInTheDocument();
      expect(screen.getByText('No transcript for this call.')).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('shows a status it does not know, and a cost in the organization’s currency', async () => {
    const { CallDetail } = await import('./CallDetail.tsx');
    const odd = record({ status: 'parked', cost: 3 }, { id: 'c3' });
    mockApi({ [`GET ${M}/call-events`]: page([]) });
    show(<CallDetail record={odd} />);
    expect(screen.getByText('parked')).toBeInTheDocument();
    expect(screen.getByText(/^Cost /)).toBeInTheDocument();
  });

  it('writes down what was said in a recorded call', async () => {
    const { CallDetail } = await import('./CallDetail.tsx');
    const done = { status: 'completed', recordingUrl: 'https://r.example/1.mp3' };
    const words = `POST ${API}/calls/c4/words`;
    const api = mockApi({ [`GET ${M}/calls/c4`]: record(done, { id: 'c4' }), [`GET ${M}/call-events`]: page([]), [words]: { status: 400, body: { error: 'The AI is busy.' } } });
    show(<CallDetail record={record(done, { id: 'c4' })} />);
    api.set(`GET ${M}/calls/c4`, record({ ...done, transcript: 'Ravi: Friday' }, { id: 'c4' }));
    await userEvent.click(screen.getByRole('button', { name: 'Write down what was said' }));
    expect(await screen.findByText('The AI is busy.')).toBeInTheDocument();
    // What was heard is there already; only the summary is still missing.
    const again = await screen.findByRole('button', { name: 'Write a summary' });
    const finished = record({ ...done, transcript: 'Ravi: Friday', summary: 'Ravi wants it on Friday.', sentiment: 'positive', outcome: 'Agreed' }, { id: 'c4' });
    api.set(words, finished);
    api.set(`GET ${M}/calls/c4`, finished);
    await userEvent.click(again);
    expect(await screen.findByText('Ravi wants it on Friday.')).toBeInTheDocument();
    expect(screen.getByText('Positive')).toBeInTheDocument();
    expect(screen.getByText('Outcome: Agreed')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Write/ })).not.toBeInTheDocument();
  });

  it('lists call events by level, with the call each belongs to', async () => {
    const withCall = { ...record({ message: 'Ringing', level: 'info', kind: 'ringing', provider: 'exotel', totalMs: 1200, call: 'c1' }, { id: 'e1' }), refs: { call: { id: 'c1', title: 'Ravi', module: 'calls' } } } as unknown as PortalRecord;
    const plain = { ...withCall, id: 'e3', values: { message: 'Placed', level: 'info', call: 'c1' } } as PortalRecord;
    const loose = record({ message: 'Lost', level: 'odd', kind: 'zzz' }, { id: 'e2' });
    const api = mockApi({ [`GET ${API}/logs/call-events`]: logs([withCall, loose, plain], { info: 1 }) });
    show(<CallEvents title="Event log" />);
    await userEvent.click(await screen.findByText('Ringing', { selector: 'td *, td' }));
    expect(await screen.findByText(/Call: Ravi · exotel · 1,200 ms/)).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByText('Placed'));
    expect(await screen.findByText('Call: Ravi')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByText('Lost'));
    expect(screen.queryByText(/^Call: /)).not.toBeInTheDocument();
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('tab', { name: /^Error/ }));
    await waitFor(() => expect(api.to(`GET ${API}/logs/call-events`).at(-1)!.query.get('f.level')).toBe('error'));
  });
});

describe('small rules of the logs', () => {
  it('words a retry, a window, a transcript and a tone', () => {
    expect(retryLine({ queued: 2, held: 1, refused: 0, items: [] })).toBe('2 queued again · 1 on hold');
    expect(windowDays('today', '2026-12-10')).toEqual({ from: '2026-12-10', to: '2026-12-10' });
    expect(windowDays('nope', '2026-12-10')).toEqual({ from: '', to: '' });
    expect(transcriptLines('no name here\nAI: Hello')).toEqual([{ who: '', text: 'no name here', ours: false }, { who: 'AI', text: 'Hello', ours: true }]);
    expect([statusTone('status', 'held'), statusTone('level', 'error'), statusTone('kind', 'error')]).toEqual(['warn', 'bad', undefined]);
  });
});

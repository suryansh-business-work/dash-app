import { palettes, qrSvg, uploadTo } from '@dashapp/platform-ui';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { defaultRegistry, SduiNode, ToneBadge, toneColor, useSdui, type NodeProps } from './render.tsx';
import { showNode } from './test/show.tsx';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<typeof import('@dashapp/platform-ui')>()), uploadTo: vi.fn() }));

const text = (t: string, more: object = {}) => ({ type: 'text', text: t, ...more });
const go = (route: string) => [{ type: 'navigate', route }];

describe('layout', () => {
  it('puts cards and sections under headings, with the actions of a section beside its title', async () => {
    const { navigate } = showNode({ type: 'column', children: [
      { type: 'card', title: 'Report a payment', children: [text('Tell us the reference.')] },
      { type: 'card', children: [text('No title')] },
      { type: 'section', title: 'Invoices', actions: [{ type: 'link', text: 'All invoices', onClick: go('payments') }], children: [text('None yet'), { type: 'divider' }] },
    ] });
    expect(await screen.findByRole('heading', { level: 2, name: 'Report a payment' })).toBeInTheDocument();
    expect(screen.getAllByRole('heading')).toHaveLength(2);
    expect(screen.getByRole('separator')).toBeInTheDocument();
    const section = screen.getByRole('heading', { level: 2, name: 'Invoices' }).parentElement!;
    await userEvent.click(within(section).getByRole('button', { name: 'All invoices' }));
    expect(navigate).toHaveBeenCalledWith('payments');
  });

  it('shares a row: growing children take the room, badges keep their width, a hidden child leaves no gap', async () => {
    showNode({ type: 'row', children: [
      text('Title', { grow: true }),
      { type: 'badge', text: 'Paid', tone: 'success' },
      { ...text('Secret'), id: 'secret', visibleWhen: { signal: 'open' } },
    ] }, { open: false });
    const cell = (of: string) => screen.getByText(of).closest('.MuiStack-root > *')!;
    await screen.findByText('Title');
    expect(cell('Title')).toHaveStyle({ flex: '1 1 auto' });
    expect(cell('Paid')).toHaveStyle({ flex: '0 0 auto' });
    const hidden = cell('Title').parentElement!.lastElementChild!;
    expect(hidden).toBeEmptyDOMElement();
    expect(hidden).toHaveStyle({ display: 'none' });
  });

  it('lets the fields of a wrapping row fill it side by side', async () => {
    showNode({ type: 'row', wrap: true, children: [
      { type: 'textField', bind: 'a', label: 'Title', grow: true },
      { type: 'select', bind: 'b', label: 'Method', options: [] },
      text('Beside'),
    ] });
    await screen.findByLabelText('Title');
    const cells = [...screen.getByText('Beside').closest('.MuiStack-root')!.children];
    expect(cells[0]).toHaveStyle({ flex: '2 1 200px' });
    expect(cells[1]).toHaveStyle({ flex: '1 1 200px' });
    expect(cells[2]).toHaveStyle({ flex: '0 1 auto' });
  });

  it('skips what it does not know, so an older page survives a newer server', async () => {
    const { view } = showNode({ type: 'column', gap: 'wide', children: [{ type: 'hologram' }, 'noise', { text: 'no type' }, text('Still here')] });
    expect(await screen.findByText('Still here')).toBeInTheDocument();
    expect(view.container).not.toHaveTextContent(/noise|no type/);
  });

  it('shows a panel only while its condition holds', async () => {
    showNode({ type: 'column', children: [
      { type: 'textField', bind: 'name', label: 'Name' },
      text('Hello', { visibleWhen: { signal: 'name', op: 'notEmpty' } }),
    ] }, { name: '' });
    const name = await screen.findByLabelText('Name');
    expect(screen.queryByText('Hello')).not.toBeInTheDocument();
    await userEvent.type(name, 'A');
    expect(screen.getByText('Hello')).toBeInTheDocument();
    await userEvent.clear(name);
    expect(screen.queryByText('Hello')).not.toBeInTheDocument();
  });
});

describe('display', () => {
  it('writes every text style, with real headings, and breaks long words', async () => {
    showNode({ type: 'column', children: ['title', 'heading', 'caption', 'label', 'mono', 'body'].map((style) => text(`A ${style}`, { style })) });
    expect(await screen.findByRole('heading', { level: 1, name: 'A title' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: 'A heading' })).toBeInTheDocument();
    expect(screen.getAllByRole('heading')).toHaveLength(2);
    expect(screen.getByText('A label')).toHaveStyle({ textTransform: 'uppercase' });
    expect(screen.getByText('A body')).toHaveStyle({ whiteSpace: 'pre-wrap' });
    for (const style of ['title', 'heading', 'caption', 'label', 'mono', 'body']) expect(screen.getByText(`A ${style}`)).toHaveStyle({ overflowWrap: 'anywhere' });
  });

  it('gives every tone its own colour', async () => {
    const tones = ['success', 'warning', 'error', 'info', 'accent', 'neutral'];
    expect(new Set(tones.map(toneColor)).size).toBe(6);
    expect(toneColor('odd')).toBe(toneColor('neutral'));
    showNode({ type: 'column', children: tones.map((tone) => ({ type: 'badge', text: tone, tone })) });
    await screen.findByText('success');
    for (const tone of tones) expect(screen.getByText(tone)).toBeInTheDocument();
  });

  it('keeps the place of a picture, and says what it shows when it does not come', async () => {
    const image = (url: string, more: object = {}) => ({ type: 'image', url, alt: url, ...more });
    showNode({ type: 'column', children: [
      image('https://cdn.example/a.jpg', { ratio: 2, fit: 'contain' }), image('/api/o/acme/files/f1'), image('/api/gone', { ratio: -1 }), image('javascript:alert(1)'), image('http://cdn.example/a.jpg'), image('tel:1'),
    ] });
    const wide = await screen.findByRole('img', { name: 'https://cdn.example/a.jpg' });
    expect(wide).toHaveAttribute('src', 'https://cdn.example/a.jpg');
    expect(wide).toHaveStyle({ objectFit: 'contain' });
    expect(wide.parentElement).toHaveStyle({ aspectRatio: '2' });
    expect(screen.getByRole('img', { name: '/api/o/acme/files/f1' })).toHaveStyle({ objectFit: 'cover' });
    fireEvent.error(screen.getByRole('img', { name: '/api/gone' }));
    expect(screen.getAllByRole('img')).toHaveLength(2);
    for (const alt of ['/api/gone', 'javascript:alert(1)', 'http://cdn.example/a.jpg', 'tel:1']) expect(screen.getByText(alt)).toBeInTheDocument();
  });

  it('draws a QR code with its label, and writes out a text too long for one', async () => {
    const long = 'a'.repeat(400);
    showNode({ type: 'column', children: [{ type: 'qr', text: 'https://a.example/t/1', label: 'Scan to follow' }, { type: 'qr', text: long, label: 'Too long' }] });
    const code = await screen.findByRole('img', { name: 'Scan to follow' });
    expect(decodeURIComponent(code.getAttribute('src')!)).toBe(`data:image/svg+xml,${qrSvg('https://a.example/t/1')}`);
    expect(screen.getByText('Scan to follow')).toHaveAttribute('aria-hidden', 'true');
    expect(screen.getAllByRole('img')).toHaveLength(1);
    expect(screen.getByText(long)).toBeInTheDocument();
    expect(screen.getByText('Too long')).toBeInTheDocument();
  });

  it('makes a figure a button only when it opens something', async () => {
    const { navigate } = showNode({ type: 'grid', children: [
      { type: 'kpi', label: 'Open tickets', value: '2', hint: 'With the team', onClick: go('support') },
      { type: 'kpi', label: 'Overdue', value: '9', tone: 'error' },
      { type: 'kpi', label: 'Paid', value: '5', tone: 'neutral' },
    ] });
    const tile = await screen.findByRole('button', { name: /Open tickets.*2.*With the team/ });
    expect(screen.getAllByRole('button')).toHaveLength(1);
    expect(tile).toHaveAttribute('type', 'button');
    // Only text may be inside a button.
    expect(tile.querySelector('p, div')).toBeNull();
    act(() => tile.focus());
    await userEvent.keyboard('{Enter}');
    expect(navigate).toHaveBeenCalledWith('support');
    expect(screen.getByText('9')).toHaveStyle({ color: palettes.dark.error });
  });

  it('shows progress with a name and never past its ends', async () => {
    showNode({ type: 'column', children: [
      { type: 'progress', value: 0.456, label: '46% complete' },
      { type: 'progress', value: 1.2 },
      { type: 'progress', value: 'odd' },
    ] });
    expect(await screen.findByRole('progressbar', { name: '46% complete' })).toHaveAttribute('aria-valuenow', '46');
    expect(screen.getByText('46% complete')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: '100%' })).toHaveAttribute('aria-valuenow', '100');
    expect(screen.getByRole('progressbar', { name: '0%' })).toHaveAttribute('aria-valuenow', '0');
  });

  it('lists facts as terms with values, and a dash for a missing one', async () => {
    showNode({ type: 'column', children: [{ type: 'keyValue', items: [{ label: 'Status', value: 'Paid' }, { label: 'Note', value: '' }] }, { type: 'keyValue' }] });
    expect(await screen.findByText('Status')).toBeInTheDocument();
    expect(screen.getAllByRole('term').map((e) => e.textContent)).toEqual(['Status', 'Note']);
    expect(screen.getAllByRole('definition').map((e) => e.textContent)).toEqual(['Paid', '—']);
  });

  it('draws a chart whose figures can also be read as a table', async () => {
    showNode({ type: 'column', children: [
      { type: 'chart', kind: 'line', title: 'Won deals', labels: ['May', 'June'], series: [{ label: 'Won', data: [1, 2] }], format: 'currency', currency: 'EUR' },
      { type: 'chart', kind: 'bar', labels: ['May'], series: [{ label: 'Leads', data: [0.5] }, { label: 'Lost', data: [0.25] }], format: 'percent' },
      { type: 'chart', title: 'Nothing yet' },
    ] });
    expect(await screen.findByRole('heading', { name: 'Won deals' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Leads, Lost' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Nothing yet' })).toBeInTheDocument();
    expect(screen.getAllByRole('img')).toHaveLength(2);
    const tables = screen.getAllByRole('button', { name: 'Table' });
    await userEvent.click(tables[0]!);
    expect(within(screen.getByRole('table')).getByRole('cell', { name: 'June' })).toBeInTheDocument();
    expect(within(screen.getByRole('table')).getAllByRole('cell', { name: /€|EUR/ })).toHaveLength(2);
    await userEvent.click(tables[1]!);
    expect(within(screen.getAllByRole('table')[1]!).getAllByRole('cell', { name: /%/ })).toHaveLength(2);
  });

  it('shows the steps of a funnel as a list, each as wide as its share of the largest', async () => {
    const { view } = showNode({ type: 'column', children: [{ type: 'funnel', steps: [{ label: 'Leads', value: 10, note: null }, { label: 'Won', value: 2, note: 'one in five' }] }, { type: 'funnel' }] });
    const steps = await screen.findAllByRole('listitem');
    expect(steps.map((s) => s.textContent)).toEqual(['Leads10', 'Won2 · one in five']);
    expect(view.container.querySelectorAll('[role=listitem] > :last-child > *')[1]).toHaveStyle({ width: '20%' });
  });

  it('says which steps of a timeline are done, and names the button of each step', async () => {
    const { navigate } = showNode({ type: 'column', children: [{ type: 'timeline', items: [
      { title: 'Design', subtitle: 'In May', done: true },
      { title: 'Build', tone: 'info', actionLabel: 'Mark done', onClick: go('done/build') },
      { title: 'Launch', actionLabel: 'Mark done' },
    ] }, { type: 'timeline' }] });
    const [design, build, launch] = await screen.findAllByRole('listitem');
    expect(within(design!).getByTitle('Done')).toBeInTheDocument();
    expect(within(design!).getByText('In May')).toBeInTheDocument();
    expect(within(build!).getByTitle('Not done')).toBeInTheDocument();
    await userEvent.click(within(launch!).getByRole('button', { name: 'Mark done: Launch' }));
    expect(navigate).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole('button', { name: 'Mark done: Build' }));
    expect(navigate).toHaveBeenCalledWith('done/build');
  });

  it('interrupts a screen reader only for an error, and explains an empty place', async () => {
    showNode({ type: 'column', children: [
      { type: 'banner', text: 'The team is waiting.', tone: 'info' },
      { type: 'banner', text: 'Overdue.', tone: 'warning' },
      { type: 'banner', text: 'All paid.', tone: 'success' },
      { type: 'banner', text: 'Stopped.', tone: 'error' },
      { type: 'empty', title: 'No milestones yet', text: 'The team lists them here.' },
    ] });
    expect(await screen.findByRole('alert')).toHaveTextContent('Stopped.');
    expect(screen.getAllByRole('status').map((e) => e.textContent)).toEqual(['The team is waiting.', 'Overdue.', 'All paid.']);
    expect(screen.getByText('No milestones yet')).toBeInTheDocument();
    expect(screen.getByText('The team lists them here.')).toBeInTheDocument();
  });
});

describe('input', () => {
  it('binds fields of every kind to their signals', async () => {
    const field = (inputType: string | undefined, bind: string) => ({ type: 'textField', bind, label: bind, inputType });
    showNode({ type: 'column', children: [
      field('number', 'amount'), field('date', 'due'), field('email', 'mail'), field('color', 'odd'), field(undefined, 'plain'),
      { type: 'textField', bind: 'notes', label: 'notes', multiline: true },
      text('Enough', { visibleWhen: { signal: 'amount', op: 'eq', value: '25' } }),
    ] });
    expect(await screen.findByLabelText('amount')).toHaveAttribute('type', 'number');
    expect(screen.getByLabelText('due')).toHaveAttribute('type', 'date');
    expect(screen.getByLabelText('mail')).toHaveAttribute('type', 'email');
    expect(screen.getByLabelText('odd')).toHaveAttribute('type', 'text');
    expect(screen.getByLabelText('plain')).toHaveAttribute('type', 'text');
    expect(screen.getByLabelText('notes').tagName).toBe('TEXTAREA');
    await userEvent.type(screen.getByLabelText('amount'), '25');
    expect(screen.getByText('Enough')).toBeInTheDocument();
  });

  it('reads a field error out with its field, and nothing while there is none', async () => {
    const errors = { errors: 'f.errors' };
    showNode({ type: 'column', children: [
      { type: 'textField', bind: 'f.name', label: 'Name', field: 'name', ...errors },
      { type: 'textField', bind: 'f.city', label: 'City', field: 'city', ...errors },
      { type: 'textField', bind: 'f.zip', label: 'Postcode', ...errors },
      { type: 'select', bind: 'f.plan', label: 'Plan', field: 'plan', options: [{ value: 'a', label: 'Basic' }], ...errors },
      { type: 'button', label: 'Check', onClick: [{ type: 'set', signal: 'f.errors', value: { name: 'Enter a name.', plan: 'Pick a plan.' } }] },
    ] });
    expect(await screen.findByLabelText('Name')).toBeValid();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(screen.getByLabelText('Name')).toBeInvalid();
    expect(screen.getByLabelText('Name')).toHaveAccessibleDescription('Enter a name.');
    expect(screen.getAllByRole('alert').map((e) => e.textContent)).toEqual(['Enter a name.', 'Pick a plan.']);
    expect(screen.getByLabelText('City')).toBeValid();
    expect(screen.getByLabelText('Postcode')).toBeValid();
  });

  it('picks an option with the keyboard alone', async () => {
    showNode({ type: 'column', children: [
      { type: 'select', bind: 'plan', label: 'Plan', options: [{ value: 'a', label: 'Basic' }, { value: 'b', label: 'Pro' }] },
      text('Pro it is', { visibleWhen: { signal: 'plan', op: 'eq', value: 'b' } }),
    ] }, { plan: 'a' });
    const plan = await screen.findByRole('combobox', { name: 'Plan' });
    act(() => plan.focus());
    await userEvent.keyboard('{Enter}{ArrowDown}{Enter}');
    expect(screen.getByText('Pro it is')).toBeInTheDocument();
    expect(plan).toHaveTextContent('Pro');
  });

  it('turns fields and buttons off while their condition does not hold', async () => {
    const enabledWhen = { signal: 'agree' };
    showNode({ type: 'column', children: [
      { type: 'textField', bind: 'a', label: 'Reference', enabledWhen },
      { type: 'select', bind: 'b', label: 'Method', options: [], enabledWhen },
      { type: 'button', label: 'Pay', enabledWhen },
      { type: 'button', label: 'Agree', variant: 'text', onClick: [{ type: 'set', signal: 'agree', value: true }] },
    ] }, { agree: false });
    expect(await screen.findByLabelText('Reference')).toBeDisabled();
    expect(screen.getByRole('combobox', { name: 'Method' })).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByRole('button', { name: 'Pay' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Agree' }));
    expect(screen.getByLabelText('Reference')).toBeEnabled();
    expect(screen.getByRole('combobox', { name: 'Method' })).not.toHaveAttribute('aria-disabled');
    expect(screen.getByRole('button', { name: 'Pay' })).toBeEnabled();
  });

  it('draws every kind of button, and a busy one cannot be pressed again', async () => {
    let release = () => {};
    const answered = new Promise<void>((done) => { release = done; });
    const { fetcher } = showNode({ type: 'row', children: [
      { type: 'button', label: 'Save', variant: 'primary', busy: 'busy', onClick: [{ type: 'request', method: 'POST', url: '/api/save', busy: 'busy' }] },
      { type: 'button', label: 'Back', variant: 'secondary' },
      { type: 'button', label: 'Close', variant: 'text' },
      { type: 'button', label: 'Delete', variant: 'danger' },
    ] }, {}, { 'POST /api/save': async () => { await answered; return { data: null }; } });
    const save = await screen.findByRole('button', { name: 'Save' });
    expect(screen.getByRole('button', { name: 'Back' })).toHaveClass('MuiButton-outlined');
    expect(screen.getByRole('button', { name: 'Close' })).toHaveClass('MuiButton-text');
    expect(screen.getByRole('button', { name: 'Delete' })).toHaveClass('MuiButton-contained', 'MuiButton-colorError');
    await userEvent.click(save);
    expect(save).toBeDisabled();
    expect(save).toHaveAttribute('aria-busy', 'true');
    expect(save).toHaveAccessibleName('Save');
    release();
    await waitFor(() => expect(save).toBeEnabled());
    expect(save).not.toHaveAttribute('aria-busy');
    expect(fetcher.mock.calls.filter(([m]) => m === 'POST')).toHaveLength(1);
  });

  it('sends a picture as soon as it is chosen, and says what is wrong with one', async () => {
    const sent = vi.mocked(uploadTo).mockRejectedValueOnce(new Error('Too large.')).mockResolvedValueOnce({ id: 'f1', name: 'door.png', mime: 'image/png', size: 3 });
    const node = { type: 'capture', mode: 'photo', bind: 'photo', label: 'Take a photo', url: '/api/o/acme/files', errors: 'errors', field: 'photo' };
    const { view } = showNode({ type: 'column', children: [node, text('Sent', { visibleWhen: { signal: 'photo' } })] }, { photo: null, errors: { photo: 'Take a photo of the delivery.' } });
    expect(await screen.findByRole('alert')).toHaveTextContent('Take a photo of the delivery.');
    const input = view.container.querySelector('input[type=file]') as HTMLInputElement;
    fireEvent.change(input, { target: { files: [] } }); // the camera was closed without a picture
    expect(sent).not.toHaveBeenCalled();
    const file = new File(['abc'], 'door.png', { type: 'image/png' });
    await userEvent.upload(input, file);
    expect(await screen.findByText('Too large.')).toBeInTheDocument();
    await userEvent.upload(input, file);
    expect(await screen.findByText('Sent')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(sent).toHaveBeenLastCalledWith('/api/o/acme/files', file);
  });

  it('moves between tabs with the arrow keys; an unknown tab selects none', async () => {
    const tabs = [{ id: 'a', label: 'Milestones' }, { id: 'b', label: 'Updates' }];
    showNode({ type: 'column', children: [{ type: 'tabs', bind: 'tab', tabs }, text('News', { visibleWhen: { signal: 'tab', op: 'eq', value: 'b' } })] }, { tab: 'gone' });
    const list = await screen.findByRole('tablist', { name: 'Views' });
    expect(within(list).queryByRole('tab', { selected: true })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Milestones' }));
    expect(screen.getByRole('tab', { name: 'Milestones' })).toHaveAttribute('aria-selected', 'true');
    await userEvent.keyboard('{ArrowRight}{Enter}');
    expect(screen.getByRole('tab', { name: 'Updates' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('News')).toBeInTheDocument();
  });
});

describe('a portal\'s own nodes', () => {
  it('adds to the known ones and can read and write the signals of the screen', async () => {
    function Stars({ node }: NodeProps) {
      const { store, registry } = useSdui();
      return (
        <>
          <button type="button" onClick={() => store.set('stars', 5)}>Rate</button>
          <ToneBadge text={`${Object.keys(registry).length - Object.keys(defaultRegistry).length} more`} tone="accent" />
          <SduiNode node={node.inner as NodeProps['node']} />
        </>
      );
    }
    showNode({ type: 'stars', inner: text('Thank you', { visibleWhen: { signal: 'stars', op: 'eq', value: 5 } }) }, {}, {}, { registry: { stars: Stars } });
    await userEvent.click(await screen.findByRole('button', { name: 'Rate' }));
    expect(screen.getByText('Thank you')).toBeInTheDocument();
    expect(screen.getByText('1 more')).toBeInTheDocument();
  });

  it('cannot be used outside a screen', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    expect(() => render(<SduiNode node={{ type: 'text' }} />)).toThrow('inside an SDUI screen');
  });
});

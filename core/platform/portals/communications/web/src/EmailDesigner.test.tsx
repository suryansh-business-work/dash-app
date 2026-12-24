import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { columnsOf, designOf, firstDesign, firstMjml, newBlock, type Block, type Design } from './design.ts';
import { EmailDesigner } from './EmailDesigner.tsx';
import { EmailTemplates } from './EmailTemplates.tsx';
import { API, definition, M, member, page } from './fixtures.ts';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), CodeEditor: (await import('./test/stubs.tsx')).CodeEditor }));

let now: Design;
function Held({ start }: Readonly<{ start: Design }>) {
  const [design, setDesign] = useState(start);
  now = design;
  return <EmailDesigner design={design} onChange={setDesign} onHtml={() => undefined} />;
}
const open = (blocks: Block[]) => renderPage(<Held start={{ color: '#1f2933', background: '', blocks }} />, { definition, session: member });
const block = (name: string) => within(screen.getByRole('group', { name }));
const type = async (box: HTMLElement, text: string) => {
  await userEvent.clear(box);
  if (text) await userEvent.type(box, text);
};
const pick = async (box: HTMLElement, option: string) => {
  await userEvent.click(box);
  await userEvent.click(screen.getByRole('option', { name: option }));
};

describe('The block editor', () => {
  it('adds every kind of block and fills it', async () => {
    open([]);
    expect(screen.getByText('Nothing here yet.')).toBeInTheDocument();
    for (const k of ['Heading', 'Text', 'Button', 'Picture', 'Line', 'Space']) await userEvent.click(screen.getByRole('button', { name: `+ ${k}` }));
    await type(block('block 1').getByLabelText('Text'), 'Shipped');
    await pick(block('block 1').getByLabelText('Side'), 'Middle');
    await type(block('block 2').getByLabelText('Text'), 'Hi');
    await pick(block('block 2').getByLabelText('Side'), 'Right');
    await type(block('block 3').getByLabelText('Text on it'), 'Track');
    await type(block('block 3').getByLabelText('Link'), 'https://acme.com');
    await pick(block('block 3').getByLabelText('Side'), 'Middle');
    await type(block('block 4').getByLabelText('Picture address'), 'https://acme.com/a.png');
    await type(block('block 4').getByLabelText('What it shows'), 'A box');
    await type(block('block 4').getByLabelText('Link'), 'tel:1');
    await type(block('block 4').getByLabelText('Width'), '200');
    await pick(block('block 4').getByLabelText('Side'), 'Right');
    await type(block('block 6').getByLabelText('Height'), '40');
    expect(now.blocks).toEqual([
      { type: 'heading', text: 'Shipped', align: 'center' },
      { type: 'text', text: 'Hi', align: 'right' },
      { type: 'button', label: 'Track', url: 'https://acme.com', align: 'center' },
      { type: 'image', url: 'https://acme.com/a.png', alt: 'A box', link: 'tel:1', width: 200, align: 'right' },
      { type: 'divider' },
      { type: 'spacer', height: 40 },
    ]);
    await type(block('block 4').getByLabelText('Width'), '');
    expect(now.blocks[3]).toMatchObject({ width: null });
  });

  it('moves, copies, removes and drags blocks', async () => {
    const heading = (text: string): Block => ({ type: 'heading', text, align: 'left' });
    open([heading('A'), heading('B'), heading('C')]);
    const order = () => now.blocks.map((b) => (b as { text: string }).text).join('');
    expect(screen.getByRole('button', { name: 'Move block 1 up' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Move block 3 down' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Move block 1 down' }));
    expect(order()).toBe('BAC');
    await userEvent.click(screen.getByRole('button', { name: 'Move block 3 up' }));
    expect(order()).toBe('BCA');
    await userEvent.click(screen.getByRole('button', { name: 'Copy block 1' }));
    expect(order()).toBe('BBCA');
    await userEvent.click(screen.getByRole('button', { name: 'Remove block 2' }));
    expect(order()).toBe('BCA');
    const at = (n: number) => screen.getByRole('group', { name: `block ${n}` });
    // Something dragged in from elsewhere is not a block.
    expect(fireEvent.dragOver(at(1))).toBe(true);
    fireEvent.drop(at(1));
    expect(order()).toBe('BCA');
    fireEvent.dragStart(screen.getByTestId('drag block 3'));
    expect(fireEvent.dragOver(at(1))).toBe(false);
    fireEvent.drop(at(1));
    expect(order()).toBe('ABC');
    fireEvent.dragStart(screen.getByTestId('drag block 3'));
    fireEvent.dragEnd(screen.getByTestId('drag block 3'));
    fireEvent.drop(at(1));
    expect(order()).toBe('ABC');
  });

  it('puts blocks next to each other, and colours the email', async () => {
    open([newBlock('columns')]);
    const second = within(screen.getByRole('group', { name: 'block 1, column 2, block 1' }));
    await type(second.getByLabelText('Text'), 'Right side');
    expect(screen.getAllByRole('button', { name: '+ Columns' })).toHaveLength(1);
    await pick(screen.getByLabelText('How many'), '3 columns');
    expect((now.blocks[0] as { columns: unknown[] }).columns).toHaveLength(3);
    await userEvent.click(screen.getByRole('switch', { name: 'Colour behind the email' }));
    expect(now.background).toBe('#f4f5f7');
    await type(screen.getByLabelText('Behind the email'), '#ffffff');
    await type(screen.getByLabelText('Buttons and links'), '#0a7d4f');
    expect(now).toMatchObject({ background: '#ffffff', color: '#0a7d4f' });
    await userEvent.click(screen.getByRole('switch', { name: 'Colour behind the email' }));
    expect(now.background).toBe('');
    const text = (t: string): Block => ({ type: 'text', text: t, align: 'left' });
    expect(columnsOf([{ blocks: [text('a')] }, { blocks: [text('b')] }, { blocks: [text('c')] }], 2)).toEqual([{ blocks: [text('a')] }, { blocks: [text('b'), text('c')] }]);
  });

  it('reads a kept design, or none', () => {
    expect(designOf('{"blocks":[]}')).toEqual({ color: '#1f2933', background: '', blocks: [] });
    expect(designOf('{"color":"#111111","background":"#222222","blocks":[]}')).toEqual({ color: '#111111', background: '#222222', blocks: [] });
    for (const raw of ['', 'null', '{}', '{broken']) expect(designOf(raw)).toBeNull();
    expect(firstDesign('').blocks[0]).toMatchObject({ text: 'Heading' });
  });
});

describe('A template made of blocks', () => {
  const html = record({ name: 'welcome', channel: 'email', category: 'utility', subject: 'Welcome', body: '<p>Hi</p>', active: true, status: 'approved' }, { id: 't1', version: 3 });
  const rendered = { html: '<table>Hello</table>', body: '<table>Hello {{name}}</table>', subject: 'Welcome', errors: [], warnings: [], variables: [], wrapped: false };
  const RENDER = `POST ${API}/email/render`;
  const PUT = `PUT ${M}/templates/t1`;
  const setup = async (template = html) => {
    const api = mockApi({
      [`GET ${M}/templates`]: page([template]), [`GET ${M}/fragments`]: page([]), [`GET ${API}/email/usage`]: { items: [] }, [RENDER]: rendered,
      [`GET ${API}/library`]: { items: [], fragment: { key: 'general', id: null, changed: false } },
      [PUT]: ({ body }: { body: unknown }) => ({ ...template, values: { ...(body as { values: object }).values, body: '<table>Written by the server</table>' }, version: 4 }),
    });
    renderPage(<EmailTemplates title="Email templates" />, { definition, session: member });
    await userEvent.click(await screen.findByText('welcome'));
    return api;
  };
  const sure = async (button: string) => {
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: button }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  };
  const values = (api: Awaited<ReturnType<typeof setup>>, n: number) => (api.to(PUT)[n]!.body as { values: Record<string, unknown> }).values;

  it('goes from HTML to blocks, saves them, and back to HTML', async () => {
    const api = await setup();
    await userEvent.click(screen.getByRole('button', { name: 'Make it with blocks' }));
    await sure('Cancel');
    expect(screen.getByLabelText('Body (HTML)')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Make it with blocks' }));
    await sure('Use blocks');
    expect(screen.queryByLabelText('Body (HTML)')).not.toBeInTheDocument();
    expect(screen.getByLabelText('{{name}}')).toBeInTheDocument();
    await type(block('block 1').getByLabelText('Text'), 'Good to see you');
    await waitFor(() => expect(api.to(RENDER).at(-1)!.body).toMatchObject({ body: '', design: { blocks: [{ text: 'Good to see you' }, { type: 'text' }] } }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('All changes saved')).toBeInTheDocument();
    expect(JSON.parse(String(values(api, 0).design))).toMatchObject({ blocks: [{ text: 'Good to see you' }, {}] });
    expect(values(api, 0).body).toBe('<p>Hi</p>');

    await userEvent.click(screen.getByRole('button', { name: 'Write with AI' }));
    expect(screen.getByText(/It writes HTML, which takes the place of the blocks/)).toBeInTheDocument();
    await sure('Cancel');
    await userEvent.click(screen.getByRole('button', { name: 'Go on in HTML' }));
    await sure('Use HTML');
    expect(await screen.findByLabelText('Body (HTML)')).toHaveValue('<table>Hello {{name}}</table>');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(PUT)).toHaveLength(2));
    expect(values(api, 1)).toMatchObject({ design: null, body: '<table>Hello {{name}}</table>' });
  });

  it('opens one made of blocks, and says what is wrong with a block', async () => {
    const api = await setup(record({ ...html.values, design: JSON.stringify(firstDesign('Welcome')) }, { id: 't1', version: 3 }));
    expect(screen.getByText('All changes saved')).toBeInTheDocument();
    api.set(RENDER, { status: 422, body: { error: 'Block 1 (Heading): needs a text' } });
    await type(block('block 1').getByLabelText('Text'), '');
    expect(await screen.findByText('Block 1 (Heading): needs a text')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Go on in HTML' }));
    await sure('Use HTML');
    expect(await screen.findAllByText('Block 1 (Heading): needs a text')).toHaveLength(2);
    expect(screen.queryByLabelText('Body (HTML)')).not.toBeInTheDocument();
  });

  it('goes from HTML to MJML, saves it, and back to HTML', async () => {
    const api = await setup();
    await userEvent.click(screen.getByRole('button', { name: 'Write it in MJML' }));
    await sure('Use MJML');
    const source = screen.getByLabelText('MJML');
    expect(source).toHaveValue(firstMjml('Welcome'));
    expect(firstMjml('')).toContain('>Heading<');
    await type(source, '');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Write the MJML')).toBeInTheDocument();
    await type(source, '<mjml>Hello</mjml>');
    await waitFor(() => expect(api.to(RENDER).at(-1)!.body).toMatchObject({ body: '', mjml: expect.stringContaining('<mjml>Hello</mjml>') as string }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('All changes saved')).toBeInTheDocument();
    expect(values(api, 0)).toMatchObject({ design: null, mjml: expect.stringContaining('<mjml>Hello</mjml>') as string });
    await userEvent.click(screen.getByRole('button', { name: 'Write with AI' }));
    expect(screen.getByText(/takes the place of the MJML/)).toBeInTheDocument();
    await sure('Cancel');
    await userEvent.click(screen.getByRole('button', { name: 'Go on in HTML' }));
    expect(await screen.findByText(/You get the HTML of this MJML/)).toBeInTheDocument();
    await sure('Use HTML');
    expect(await screen.findByLabelText('Body (HTML)')).toHaveValue('<table>Hello {{name}}</table>');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(PUT)).toHaveLength(2));
    expect(values(api, 1)).toMatchObject({ design: null, mjml: null, body: '<table>Hello {{name}}</table>' });
  });
});

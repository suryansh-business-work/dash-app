import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member, owner } from '../fixtures.ts';
import { CampaignWizard } from './CampaignWizard.tsx';
import { EmailPage } from './EmailBlocks.tsx';
import { EmailLook, OwnFields } from './EmailLook.tsx';
import { newBlock, readDesign } from './email.ts';

vi.setConfig({ testTimeout: 30_000 });

const PREVIEW = `POST ${API}/email-design/preview`;
const page = (html = '<p>As it will be</p>') => ({ html, size: 1200, most: 9000, problem: null });
const list = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const picture = 'https://marketing.example/api/p/acme/media/m1/sig/logo.png';
const library = {
  [`GET ${API}/m/media`]: list([record({ name: 'Logo', altText: 'Acme', file: { id: 'f1', mime: 'image/png' } as never }, { id: 'm1' })]),
  [`POST ${API}/media/m1/address`]: { url: picture },
};
const fromLibrary = async (open: string) => {
  await userEvent.click(screen.getByRole('button', { name: open }));
  await userEvent.click(await screen.findByRole('button', { name: 'Use' }));
  await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Media library' })).toBeNull());
};
const pick = async (box: HTMLElement, label: string, option: string) => {
  await userEvent.click(within(box).getByLabelText(label));
  await userEvent.click(screen.getByRole('option', { name: option }));
};
const block = (title: string) => screen.getByRole('group', { name: title });

describe('Email of blocks', () => {
  const kept = { noLogo: true, blocks: [{ kind: 'text', text: 'Hi' }, { kind: 'line' }] };
  const old = (design: string | null) => record({ name: 'Winter', channel: 'email', status: 'planned', audience: 'a1', subject: 'Hi', bodyMode: 'blocks', body: '<p>Hi</p>', design }, { id: 'c1' });
  const hand = { reached: 0, leftOut: 0, reasons: [], items: [], total: 0, page: 1, pageSize: 25, hand: { exclude: [], include: [], leaveOut: [] } };
  const base = (design: string | null) => ({
    ...library, [PREVIEW]: page(), [`GET ${API}/m/audiences`]: list([record({ name: 'Buyers', memberCount: 12 }, { id: 'a1' })]), [`GET ${API}/m/campaigns/c1`]: old(design),
    [`GET ${API}/campaigns/c1/people`]: hand, [`PUT ${API}/m/campaigns/c1`]: old(design), [`GET ${API}/contact-fields`]: { items: [{ key: 'birthday', label: 'Birthday' }] },
  });
  const onDone = vi.fn();
  const open = async () => {
    renderPage(<CampaignWizard id="c1" onCancel={vi.fn()} onDone={onDone} />, { definition, session: member });
    await screen.findByRole('heading', { name: 'Edit Winter' });
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
  };

  it('starts from an example, checks each block and is kept as it was made', async () => {
    const api = mockApi(base(null));
    await open();
    await userEvent.click(screen.getByRole('button', { name: 'Birthday' }));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(await screen.findByText('Add at least one block')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('group', { name: 'Start from' })).getByRole('button', { name: 'Offer' }));
    expect(screen.queryByRole('group', { name: 'Start from' })).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    const first = block('1. Picture');
    expect(await within(first).findByText('Give the picture\'s address')).toBeInTheDocument();
    expect(within(first).getByText('Say what the picture shows')).toBeInTheDocument();
    expect(within(block('4. Button')).getByText('Say where the button leads')).toBeInTheDocument();

    await fromLibrary('Pick from the media library');
    expect(within(first).getByLabelText('Picture address')).toHaveValue(picture);
    expect(within(first).getByLabelText('What the picture shows')).toHaveValue('Acme');
    await userEvent.type(within(first).getByLabelText('What the picture shows'), ' shop');
    await fromLibrary('Pick from the media library');
    expect(within(first).getByLabelText('What the picture shows')).toHaveValue('Acme shop');
    await userEvent.type(within(first).getByLabelText('Where it leads (optional)'), 'acme.com');
    await userEvent.type(within(block('4. Button')).getByLabelText('Where it leads'), 'https://acme.com/offer');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(await within(first).findByText('Use a link that starts with https://, mailto: or tel:')).toBeInTheDocument();
    await userEvent.clear(within(first).getByLabelText('Where it leads (optional)'));

    await userEvent.click(screen.getByRole('button', { name: 'Birthday' }));
    expect(within(block('3. Text')).getByLabelText('Text')).toHaveValue('Hi {{first_name|there}}, here is something for you.{{birthday}}');
    await userEvent.click(screen.getByRole('button', { name: 'Add a block' }));
    const added = block('5. Text');
    await pick(added, 'What it is', 'Picture with text');
    await pick(block('5. Picture with text'), 'Picture', 'Right of the text');
    await pick(block('5. Picture with text'), 'What it is', 'Space');
    await pick(block('5. Space'), 'Size', 'Large');
    expect(within(block('5. Space')).queryByLabelText('Place')).toBeNull();
    await userEvent.click(screen.getByLabelText('Leave out the logo'));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Save campaign' }));
    await waitFor(() => expect(onDone).toHaveBeenCalledWith('c1'));
    const { values } = api.to(`PUT ${API}/m/campaigns/c1`)[0]!.body as { values: Record<string, unknown> };
    expect(values).toMatchObject({ bodyMode: 'blocks', body: null });
    expect(values).not.toHaveProperty('blocks');
    const design = readDesign(String(values.design));
    expect(design.noLogo).toBe(true);
    expect(design.blocks.map((b) => b.kind)).toEqual(['picture', 'title', 'text', 'button', 'space']);
    expect(design.blocks[0]).toMatchObject({ picture, alt: 'Acme shop', link: '' });
    expect(design.blocks[4]).toMatchObject({ align: 'right', size: 'large' });
  });

  it('opens what was kept, shows how it looks and says when that does not work', async () => {
    const api = mockApi({ ...base(JSON.stringify(kept)), [PREVIEW]: { ...page(), size: 9500 } });
    await open();
    expect(block('2. Line')).toBeInTheDocument();
    expect(screen.getByLabelText('Leave out the logo')).toBeChecked();
    expect(await screen.findByText(/9,500 of 9,000 characters/)).toBeInTheDocument();
    expect(screen.getByTitle('How it looks')).toBeInTheDocument();
    expect(api.to(PREVIEW)[0]?.body).toEqual({ design: { noLogo: true, blocks: [newBlock('text', { text: 'Hi' }), newBlock('line')] } });
    api.set(PREVIEW, { status: 422, body: { error: 'Block 1 is too long' } });
    await userEvent.type(within(block('1. Text')).getByLabelText('Text'), '!');
    expect(await screen.findByText('Block 1 is too long')).toBeInTheDocument();
    expect(screen.queryByText(/9,000 characters/)).toBeNull();
  });

  it('forgets an answer that comes after the page was left', async () => {
    const api = mockApi({ [PREVIEW]: page() });
    renderPage(<EmailPage design={readDesign('')} />, { definition, session: member }).unmount();
    await waitFor(() => expect(api.to(PREVIEW)).toHaveLength(1));
    expect(screen.queryByText(/characters/)).toBeNull();
  });
});

describe('Look of emails', () => {
  const T = `${API}/email-theme`;
  const theme = { logo: '', logoAlt: '', logoWidth: 160, logoAlign: 'left', background: '#f4f4f5', paper: '#ffffff', ink: '#1f2937', accent: '#0f766e', font: 'arial', round: 8, footer: '' };
  const save = () => userEvent.click(screen.getByRole('button', { name: 'Save look' }));

  it('is changed by a manager, who sees it at once', async () => {
    const api = mockApi({ ...library, [`GET ${T}`]: theme, [`PUT ${T}`]: { theme, changed: 2 }, [PREVIEW]: page() });
    renderPage(<EmailLook />, { definition, session: owner });
    await screen.findByLabelText('Logo address (optional)');
    expect(screen.queryByLabelText('Width of the logo')).toBeNull();
    await fromLibrary('Pick a logo from the media library');
    expect(screen.getByLabelText('What the logo says')).toHaveValue('Acme');
    await userEvent.clear(screen.getByLabelText('What the logo says'));
    await save();
    expect(await screen.findByText('Say what the logo says')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('What the logo says'), 'Acme Ltd');
    await fromLibrary('Pick a logo from the media library');
    expect(screen.getByLabelText('What the logo says')).toHaveValue('Acme Ltd');
    await userEvent.clear(screen.getByLabelText('Width of the logo'));
    await userEvent.type(screen.getByLabelText('Width of the logo'), '200');
    await save();
    expect(await screen.findByText('Saved. 2 campaigns have the new look.')).toBeInTheDocument();
    const look = { ...theme, logo: picture, logoAlt: 'Acme Ltd', logoWidth: 200 };
    expect(api.to(`PUT ${T}`).map((c) => c.body)).toEqual([look]);
    await waitFor(() => expect(api.to(PREVIEW).at(-1)?.body).toMatchObject({ theme: look }));
    api.set(`PUT ${T}`, { theme, changed: 0 });
    await save();
    expect(await screen.findByText('Saved. Campaigns take it from now on.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Take it off' }));
    await save();
    await waitFor(() => expect(api.to(`PUT ${T}`).at(-1)?.body).toMatchObject({ logo: '' }));
  });

  it('is only shown to a member, and says when it cannot load', async () => {
    const api = mockApi({ [`GET ${T}`]: { status: 500, body: { error: 'The look is not available' } }, [PREVIEW]: page() });
    renderPage(<EmailLook />, { definition, session: member });
    expect(await screen.findByText('The look is not available')).toBeInTheDocument();
    api.set(`GET ${T}`, theme);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByLabelText('Logo address (optional)')).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Pick a logo from the media library' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Save look' })).toBeNull();
  });
});

describe('Own contact fields', () => {
  const F = `${API}/contact-fields`;

  it('are named and checked by a manager', async () => {
    const api = mockApi({ [`GET ${F}`]: { items: [] }, [`PUT ${F}`]: { items: [{ key: 'shoe_size', label: 'Shoe size' }] } });
    renderPage(<OwnFields />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Add a field' }));
    const row = within(screen.getByRole('group', { name: 'Field 1' }));
    await userEvent.type(row.getByLabelText('In a message'), 'Shoe Size');
    await userEvent.click(screen.getByRole('button', { name: 'Save fields' }));
    expect(await screen.findByText('Give it a name')).toBeInTheDocument();
    expect(screen.getByText('Use small letters, digits and _, starting with a letter')).toBeInTheDocument();
    await userEvent.type(row.getByLabelText('Name'), 'Shoe size');
    await userEvent.clear(row.getByLabelText('In a message'));
    await userEvent.click(screen.getByRole('button', { name: 'Save fields' }));
    expect(await screen.findByText('Own fields saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${F}`).map((c) => c.body)).toEqual([{ items: [{ key: '', label: 'Shoe size' }] }]);
    // The server made the name a message uses.
    expect(within(screen.getByRole('group', { name: 'Field 1' })).getByLabelText('In a message')).toHaveValue('shoe_size');
  });

  it('are only shown to a member, and an error', async () => {
    const api = mockApi({ [`GET ${F}`]: { status: 500, body: { error: 'Fields are not available' } } });
    renderPage(<OwnFields />, { definition, session: member });
    expect(await screen.findByText('Fields are not available')).toBeInTheDocument();
    api.set(`GET ${F}`, { items: [{ key: 'plan', label: 'Plan' }] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByDisplayValue('Plan')).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Add a field' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Save fields' })).toBeNull();
  });
});

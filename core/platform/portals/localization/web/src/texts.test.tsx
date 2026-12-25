import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, arabic, bare, coverage, detail, hindi, job, JOBS, jobs, LANGUAGES, overview, page, renderAt, row, TEXTS, toast, translation } from './test/fixtures.tsx';
import { TextDrawer } from './TextDrawer.tsx';
import { Texts } from './Texts.tsx';
import { Wording } from './Wording.tsx';

// Whole pages, clicked through: a busy machine needs longer than the default five seconds.
vi.setConfig({ testTimeout: 30_000 });

const press = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));
const address = () => screen.getByLabelText('address').textContent;
const base = { [LANGUAGES]: overview(), [JOBS]: jobs() };
const REVIEW = `POST ${API}/texts/review`;
const TRANSLATE = `POST ${API}/translate`;

describe('Texts', () => {
  it('lists the texts of a language and filters them', async () => {
    const items = [
      row({ wording: 'Enquiries', places: 2 }),
      row({ id: 't2', text: 'Save', state: 'missing', translation: null, portals: ['shared', 'gone'], kinds: ['screen', 'odd'] }),
      row({ id: 't3', text: '{{count}} leads', one: '{{count}} lead', state: 'review', translation: translation({ origin: 'ai', value: { one: 'एक लीड', other: '{{count}} लीड' } }) }),
    ];
    const api = mockApi({ ...base, [TEXTS]: page(items) });
    renderAt(<Texts title="Texts" />);
    const table = within(await screen.findByRole('table', { name: 'Texts' }));
    expect(await table.findByText('Originally: Leads')).toBeInTheDocument();
    expect(table.getByText('Different in 2 places')).toBeInTheDocument();
    expect(table.getByText('Every portal, gone')).toBeInTheDocument();
    expect(table.getByText('{{count}} लीड')).toBeInTheDocument();
    expect(api.to(TEXTS)[0]!.query.toString()).toBe('language=hi&page=1&pageSize=25');
    await press('Columns');
    await userEvent.click(await screen.findByRole('menuitemcheckbox', { name: 'What it is' }));
    await userEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Last changed by' }));
    await userEvent.keyboard('{Escape}');
    expect(table.getByText('On the screen, odd')).toBeInTheDocument();
    expect(table.getByText('AI')).toBeInTheDocument();
    expect(table.getByText('max@acme.com')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('tab', { name: 'Needs review (2)' }));
    expect(address()).toBe('/o/acme?state=review');
    await userEvent.click(screen.getByRole('combobox', { name: 'Portal' }));
    await userEvent.click(await screen.findByRole('option', { name: 'CRM' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'What it is' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Field' }));
    await userEvent.type(screen.getByRole('searchbox', { name: 'Search the texts' }), 'lead ');
    await waitFor(() => expect(api.to(TEXTS).at(-1)!.query.toString()).toBe('language=hi&portal=crm&state=review&kind=field&q=lead&page=1&pageSize=25'));
    await press('Export');
    expect(await screen.findByRole('menuitem', { name: 'JSON' })).toHaveAttribute('href', `${API}/export?language=hi&portal=crm&state=review&kind=field&q=lead&format=json`);
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    await press('Export');
    screen.getByRole('menuitem', { name: 'Table (CSV)' }).addEventListener('click', (e) => e.preventDefault());
    await userEvent.click(screen.getByRole('menuitem', { name: 'Table (CSV)' }));
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());

    await userEvent.click(await screen.findByRole('combobox', { name: 'Language' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Arabic (العربية)' }));
    expect(await screen.findByText(/This language is switched off/)).toBeInTheDocument();
    await waitFor(() => expect(api.to(TEXTS).at(-1)!.query.get('language')).toBe('ar'));
  });

  it('says when there is only English, and when it could not load', async () => {
    const api = mockApi({ [LANGUAGES]: { status: 500, body: { error: 'Try later.' } }, [JOBS]: jobs() });
    renderAt(<Texts title="Texts" />);
    expect(await screen.findByText('Try later.')).toBeInTheDocument();
    api.set(LANGUAGES, bare());
    await press('Try again');
    expect(await screen.findByText('There is only English so far')).toBeInTheDocument();
  });

  it('approves, sends back and translates many at once', async () => {
    const api = mockApi({ ...base, [TEXTS]: page([row({ state: 'review' }), row({ id: 't2', text: 'Save', state: 'review' })]), [REVIEW]: { changed: 1 }, [TRANSLATE]: { status: 201, body: job({ total: 1 }) } });
    renderAt(<Texts title="Texts" />, '/o/acme/texts?lang=hi&state=review');
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Leads' }));
    await press('Approve');
    await toast('Approved 1 text.');
    expect(api.to(REVIEW)[0]!.body).toEqual({ language: 'hi', ids: ['t1'], approve: true });
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Leads' }));
    await press('Send back');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Send back' }));
    await toast('Sent back 1 text.');
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Save' }));
    await press('Translate with AI');
    await toast('AI translates 1 text. It then waits for review.');
    expect(api.to(TRANSLATE)[0]!.body).toEqual({ language: 'hi', ids: ['t2'] });

    await press('Approve all 2');
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(REVIEW)).toHaveLength(2);
    await press('Approve all 2');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Approve all' }));
    await waitFor(() => expect(api.to(REVIEW).at(-1)!.body).toEqual({ language: 'hi', allOf: 'all', approve: true }));
    await toast('Approved 1 text.');
    api.set(REVIEW, { status: 500, body: { error: 'Not now.' } });
    await press('Approve all 2');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Approve all' }));
    await toast('Not now.');
  });

  it('translates what is missing in a portal, and reads the texts again when the AI is done', async () => {
    const api = mockApi({ ...base, [TEXTS]: page([row()]), [TRANSLATE]: { status: 201, body: job() }, 'POST /api/o/acme/jobs/j1/cancel': job({ status: 'cancelled' }) });
    renderAt(<Texts title="Texts" />, '/o/acme/texts?portal=crm');
    await press('Translate 2 missing with AI');
    await waitFor(() => expect(api.to(TRANSLATE)[0]!.body).toEqual({ language: 'hi', portal: 'crm' }));
    const before = api.to(TEXTS).length;
    await userEvent.click(within(await screen.findByRole('article')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(api.to(TEXTS).length).toBeGreaterThan(before));
  });

  it('has nothing to translate where a portal has no texts', async () => {
    mockApi({ ...base, [TEXTS]: page([]) });
    renderAt(<Texts title="Texts" />, '/o/acme/texts?portal=hr');
    expect(await screen.findByText('No text matches.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /missing with AI/ })).toBeNull();
  });

  it('lets a member suggest, not approve', async () => {
    const api = mockApi({ ...base, [LANGUAGES]: overview({ manages: false }), [TEXTS]: page([row({ state: 'review' })]), [`GET ${API}/texts/t1`]: detail() });
    renderAt(<Texts title="Texts" />, '/o/acme/texts?state=review', 'member');
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Leads' }));
    expect(screen.getByRole('button', { name: 'Translate with AI' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Approve/ })).toBeNull();
    await userEvent.click(screen.getByRole('cell', { name: 'Leads' }));
    expect(address()).toBe('/o/acme/texts?state=review&text=t1');
    const drawer = within(await screen.findByRole('dialog', { name: 'Leads' }));
    expect(await drawer.findByRole('textbox', { name: 'Hindi (हिन्दी)' })).toHaveValue('लीड्स');
    expect(drawer.queryByRole('button', { name: /Approve|approve|Remove/ })).toBeNull();
    await userEvent.click(drawer.getByRole('button', { name: 'Close' }));
    expect(address()).toBe('/o/acme/texts?state=review');
    expect(api.to(`GET ${API}/texts/t1`)).toHaveLength(1);
  });
});

describe('One text', () => {
  const ONE = `GET ${API}/texts/t1`;
  const HI = `PUT ${API}/texts/t1/hi`;
  const languages = overview().languages;
  const show = (language = 'hi', onChanged = vi.fn(), onClose = vi.fn()) => {
    renderAt(<TextDrawer id="t1" languages={languages} language={language} manages onClose={onClose} onChanged={onChanged} />);
    return { onChanged, onClose };
  };
  const section = async (name: string) => within(await screen.findByRole('region', { name }));

  it('is saved, approved and removed', async () => {
    const api = mockApi({ [ONE]: detail({ wording: 'Enquiries', translations: [translation({ state: 'review', value: 'लीड', live: 'पुराना' })] }), [HI]: { status: 422, body: { error: 'Check the fields.', fields: { value: 'Keep {{name}} in the translation.' } } } });
    const { onChanged } = show();
    const hi = await section('Hindi (हिन्दी)');
    expect(screen.getByText('You say: Enquiries')).toBeInTheDocument();
    expect(hi.getByText('People see the approved translation until this one is approved.')).toBeInTheDocument();
    expect(hi.getByRole('button', { name: 'Approve' })).toBeEnabled();
    expect(hi.getByRole('button', { name: 'Save for review' })).toBeDisabled();
    const field = hi.getByRole('textbox');
    await userEvent.clear(field);
    expect(hi.getByRole('button', { name: 'Save and approve' })).toBeDisabled();
    await userEvent.type(field, ' ग्राहक ');
    await userEvent.click(hi.getByRole('button', { name: 'Save for review' }));
    expect(await hi.findByText('Keep {{name}} in the translation.')).toBeInTheDocument();
    expect(onChanged).not.toHaveBeenCalled();
    await userEvent.click(hi.getByRole('button', { name: 'Load again' }));
    expect(field).toHaveValue(' ग्राहक ');

    const next = translation({ state: 'review', value: 'ग्राहक', version: 3 });
    api.set(HI, { translation: next, warnings: ['The glossary translates "lead" as "लीड".'] });
    api.set(ONE, detail({ translations: [next] }));
    await userEvent.click(hi.getByRole('button', { name: 'Save for review' }));
    expect(await hi.findByText('The glossary translates "lead" as "लीड".')).toBeInTheDocument();
    await toast('Saved. It waits for approval.');
    expect(api.to(HI).at(-1)!.body).toEqual({ value: 'ग्राहक', place: '', approve: false, version: 2 });
    await waitFor(() => expect(hi.getByRole('button', { name: 'Save for review' })).toBeDisabled());

    api.set(HI, { translation: translation({ value: 'ग्राहक', version: 4 }), warnings: [] });
    api.set(ONE, detail({ translations: [translation({ value: 'ग्राहक', version: 4 })] }));
    await userEvent.click(hi.getByRole('button', { name: 'Approve' }));
    await toast('Saved and approved.');
    expect(api.to(HI).at(-1)!.body).toEqual({ value: 'ग्राहक', place: '', approve: true, version: 3 });

    api.set(`DELETE ${API}/texts/t1/hi`, { status: 200, body: null });
    api.set(ONE, detail({ translations: [] }));
    await userEvent.click(hi.getByRole('button', { name: 'Remove' }));
    await toast('The translation is removed.');
    expect(await hi.findByText('Missing')).toBeInTheDocument();
    expect(field).toHaveValue('');
  });

  it('shows what someone else saved, unless the person is writing', async () => {
    const api = mockApi({ [ONE]: detail(), [HI]: { translation: translation({ value: 'मेरा', version: 3 }), warnings: [] } });
    const { onChanged } = show();
    const hi = await section('Hindi (हिन्दी)');
    const own = await section('Your own wording in English');
    api.set(`PUT ${API}/texts/t1/en`, { translation: translation({ locale: 'en', value: 'Enquiries' }), warnings: [] });
    api.set(ONE, detail({ translations: [translation({ value: 'नया', version: 5 }), translation({ locale: 'en', value: 'Enquiries' })] }));
    await userEvent.type(own.getByRole('textbox'), 'Enquiries');
    await userEvent.click(own.getByRole('button', { name: 'Save and approve' }));
    await waitFor(() => expect(hi.getByRole('textbox')).toHaveValue('नया'));
    expect(onChanged).toHaveBeenCalledTimes(1);
    await toast('Saved and approved.');
    api.set(`DELETE ${API}/texts/t1/en`, { status: 200, body: null });
    await userEvent.click(own.getByRole('button', { name: 'Remove' }));
    await toast('The original words are back.');
  });

  it('has a field for every plural form, and tells about names, places and the glossary', async () => {
    const counted = detail({
      text: '{{count}} leads', one: '{{count}} lead', wording: '{{count}} leads', names: ['{{count}}'],
      places: [{ portal: 'shared', portalName: 'Every portal', place: '', kind: 'screen' }, { portal: 'crm', portalName: 'CRM', place: '', kind: 'odd' }],
      glossary: [{ term: 'lead', keep: false, translation: 'लीड' }, { term: 'CRM', keep: true, translation: '' }],
      translations: [translation({ value: '{{count}} लीड', state: 'outdated', said: '{{count}} enquiries' })],
    });
    const api = mockApi({ [ONE]: counted, [HI]: { translation: translation({ value: { one: 'एक', other: '{{count}} लीड' } }), warnings: [] } });
    show();
    const hi = await section('Hindi (हिन्दी)');
    expect(screen.getByText('Keep {{count}} as it is: the screen puts the real value there.')).toBeInTheDocument();
    expect(screen.getByText(/Every portal · On the screen; CRM$/)).toBeInTheDocument();
    expect(screen.getByText('Glossary: “lead” is “लीड”.')).toBeInTheDocument();
    expect(screen.getByText('Glossary: “CRM” is never translated.')).toBeInTheDocument();
    expect(hi.getByText('It was translated from “{{count}} enquiries”. Approve it when it still fits.')).toBeInTheDocument();
    expect(hi.getByRole('textbox', { name: 'Any other number' })).toHaveValue('{{count}} लीड');
    api.set(ONE, detail({ ...counted, translations: [translation({ value: { other: '{{count}} लीड' } })] }));
    await userEvent.type(hi.getByRole('textbox', { name: 'Plural form “one”' }), 'एक');
    await userEvent.click(hi.getByRole('button', { name: 'Save and approve' }));
    await waitFor(() => expect(api.to(HI)[0]!.body).toMatchObject({ value: { one: 'एक', other: '{{count}} लीड' } }));
    await waitFor(() => expect(hi.queryByText(/It was translated from/)).toBeNull());
  });

  it('can read differently in one place', async () => {
    const api = mockApi({ [ONE]: detail({ translations: [translation(), translation({ place: 'crm', value: 'ग्राहक' })] }), [HI]: { translation: translation({ place: 'crm/leads' }), warnings: [] } });
    show();
    const crm = await section('All of CRM');
    expect(crm.getByRole('textbox')).toHaveValue('ग्राहक');
    await userEvent.click(screen.getByRole('combobox', { name: 'Say it differently in' }));
    await userEvent.click(await screen.findByRole('option', { name: 'CRM · leads' }));
    const leads = await section('CRM · leads');
    await userEvent.type(leads.getByRole('textbox'), 'x');
    await userEvent.click(leads.getByRole('button', { name: 'Save for review' }));
    await waitFor(() => expect(api.to(HI)[0]!.body).toEqual({ value: 'x', place: 'crm/leads', approve: false, version: 0 }));
  });

  it('is written from right to left where the language is', async () => {
    mockApi({ [ONE]: detail() });
    show('ar');
    expect((await section('Arabic (العربية)')).getByRole('textbox')).toHaveAttribute('dir', 'rtl');
  });

  it('has a history', async () => {
    const HISTORY = `GET ${API}/texts/t1/history`;
    const api = mockApi({ [ONE]: detail({ places: [], translations: [] }), [HISTORY]: { status: 500, body: { error: 'Try later.' } }, [HI]: { translation: translation(), warnings: [] } });
    show();
    await press('Show');
    expect(await screen.findByText('Try later.')).toBeInTheDocument();
    api.set(HISTORY, { items: [] });
    await press('Try again');
    expect(await screen.findByText('Nobody has changed this text yet.')).toBeInTheDocument();
    api.set(HISTORY, { items: [
      { id: 'h1', locale: 'hi', place: 'crm', action: 'approved', value: 'नया', was: 'पुराना', by: 'olga@acme.com', at: '2026-12-01T09:00:00Z' },
      { id: 'h2', locale: 'hi', place: '', action: 'merged', value: 'पुराना', was: null, by: 'max@acme.com', at: null },
      { id: 'h3', locale: 'hi', place: '', action: 'removed', value: 'पुराना', was: 'पुराना', by: 'eva@acme.com', at: null },
    ] });
    const hi = await section('Hindi (हिन्दी)');
    await userEvent.type(hi.getByRole('textbox'), 'नया');
    await userEvent.click(hi.getByRole('button', { name: 'Save and approve' }));
    expect(await screen.findByText(/olga@acme.com · .* · before: पुराना/)).toBeInTheDocument();
    expect(screen.getByText('max@acme.com')).toBeInTheDocument();
    expect(screen.getByText('eva@acme.com')).toBeInTheDocument();
    expect(screen.getByText('merged')).toBeInTheDocument();
  });

  it('says when it is gone', async () => {
    const api = mockApi({ [ONE]: { status: 404, body: { error: 'This text is no longer used.' } } });
    const { onClose } = show();
    expect(await screen.findByText('This text is no longer used.')).toBeInTheDocument();
    api.set(ONE, detail({ one: 'Lead' }));
    await press('Try again');
    expect(await screen.findByRole('dialog', { name: 'Leads' })).toHaveTextContent('Lead');
    await press('Close');
    expect(onClose).toHaveBeenCalled();
  });
});

describe('Your wording', () => {
  const PREVIEW = `POST ${API}/rename/preview`;
  const RENAME = `POST ${API}/rename`;

  it('shows what the organization calls its things', async () => {
    const items = [row({ state: 'approved', translation: translation({ locale: 'en', value: 'Enquiries' }) }), row({ id: 't2', text: 'Save', state: 'missing', translation: null })];
    const api = mockApi({ [LANGUAGES]: overview(), [TEXTS]: page(items, { counts: coverage({ approved: 1, review: 0, missing: 9 }) }) });
    renderAt(<Wording title="Your wording" />);
    const table = within(await screen.findByRole('table', { name: 'Your wording' }));
    expect(await table.findByText('Enquiries')).toBeInTheDocument();
    expect(table.queryByText('Missing')).toBeNull();
    expect(api.to(TEXTS)[0]!.query.get('language')).toBe('en');
    expect(screen.getByRole('tab', { name: 'Yours (1)' })).toBeInTheDocument();
  });

  it('changes a word everywhere after showing the list', async () => {
    const all = Array.from({ length: 201 }, (_, i) => ({ id: `t${i}`, now: `Lead ${i}`, then: `Enquiry ${i}`, portals: ['crm'] }));
    const api = mockApi({ [LANGUAGES]: overview(), [TEXTS]: page([]), [PREVIEW]: { fromMany: 'leads', toMany: 'enquiries', items: [] }, [RENAME]: { changed: 1 } });
    renderAt(<Wording title="Your wording" />);
    await press('Use another word');
    const dialog = within(screen.getByRole('dialog', { name: 'Use another word' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Show what changes' }));
    expect(await dialog.findByText('Enter your word.')).toBeInTheDocument();
    await userEvent.type(dialog.getByRole('textbox', { name: /The word now/ }), 'Lead');
    await userEvent.type(dialog.getByRole('textbox', { name: /Your word/ }), 'Enquiry');
    await userEvent.click(dialog.getByRole('button', { name: 'Show what changes' }));
    expect(await dialog.findByText('No text has this word.')).toBeInTheDocument();
    expect(dialog.getByRole('button', { name: 'Change 0 texts' })).toBeDisabled();
    expect(dialog.getByRole('textbox', { name: 'The plural of your word' })).toHaveAttribute('placeholder', 'enquiries');

    api.set(PREVIEW, { fromMany: 'leads', toMany: 'enquiries', items: all.slice(0, 2) });
    await userEvent.type(dialog.getByRole('textbox', { name: /Its plural now/ }), 'leads');
    await userEvent.click(dialog.getByRole('combobox', { name: /Where/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'CRM' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Show what changes' }));
    const first = await dialog.findByRole('checkbox', { name: 'Change “Lead 0”' });
    expect(api.to(PREVIEW).at(-1)!.body).toEqual({ from: 'Lead', to: 'Enquiry', fromMany: 'leads', toMany: '', portal: 'crm' });
    await userEvent.click(first);
    await userEvent.click(dialog.getByRole('checkbox', { name: 'Change “Lead 1”' }));
    expect(dialog.getByRole('button', { name: 'Change 0 texts' })).toBeDisabled();
    await userEvent.click(first);
    await userEvent.click(dialog.getByRole('button', { name: 'Change 1 text' }));
    await toast('Changed 1 text.');
    expect(api.to(RENAME)[0]!.body).toEqual({ from: 'Lead', to: 'Enquiry', fromMany: 'leads', toMany: 'enquiries', portal: 'crm', ids: ['t0'] });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    api.set(PREVIEW, { fromMany: 'leads', toMany: 'enquiries', items: all });
    await press('Use another word');
    await userEvent.type(screen.getByRole('textbox', { name: /The word now/ }), 'Lead');
    await userEvent.type(screen.getByRole('textbox', { name: /Your word/ }), 'E');
    await press('Show what changes');
    expect(await screen.findByText('The first 200 are listed; all 201 change.')).toBeInTheDocument();
    await press('Cancel');
    await press('Yes, close');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('says why it could not load; members only look', async () => {
    const api = mockApi({ [LANGUAGES]: { status: 500, body: { error: 'Try later.' } }, [TEXTS]: page([]) });
    renderAt(<Wording title="Your wording" />);
    expect(await screen.findByText('Try later.')).toBeInTheDocument();
    api.set(LANGUAGES, overview({ manages: false, languages: [hindi, arabic] }));
    await press('Try again');
    expect(await screen.findByRole('table', { name: 'Your wording' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Use another word' })).toBeNull();
  });
});

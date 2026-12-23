import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { AppBuild, CheckItem, StoreDetail, StoreListing, StoreReview, StoreRow } from './api.ts';
import { fill, gone, member, options, pick, press, TECH } from './fixtures.ts';
import { StoreStatus } from './Stores.tsx';

const STATUS = `${TECH}/stores/status`;
const IOS = `${TECH}/apps/a1/store`;
const DROID = `${TECH}/apps/a2/store`;
const at = '2026-12-18T10:00:00Z';
const stop: CheckItem = { key: 'screenshots', label: 'Screenshots', state: 'stop', detail: 'No screenshot for en-US.', fix: 'Add screenshots in the listing.' };
const rows: StoreRow[] = [
  { id: 'a1', name: 'Shop', platform: 'ios', store: 'App Store', identifier: 'com.acme.shop', version: '1.4.0 (140)', storeState: 'READY_FOR_SALE', liveVersion: '1.3.0', lastSent: at, lastSentVersion: '1.4.0', blockers: [stop, { ...stop, key: 'privacy', label: 'Privacy', fix: '' }], warnings: 0, error: '', readAt: at },
  { id: 'a2', name: 'Till', platform: 'android', store: 'Google Play', identifier: 'com.acme.till', version: null, storeState: '', liveVersion: '', lastSent: null, lastSentVersion: null, blockers: [], warnings: 2, error: '', readAt: at },
  { id: 'a3', name: 'Desk', platform: 'android', store: 'Google Play', identifier: 'com.acme.desk', version: null, storeState: '', liveVersion: '', lastSent: null, lastSentVersion: null, blockers: [], warnings: 0, error: '', readAt: at },
];
const settings = {
  countries: 'only', territories: ['USA', 'IND'], distribution: 'custom', repo: 'acme/shop', path: 'fastlane', ref: 'main',
  contactFirstName: '', contactLastName: '', contactEmail: '', contactPhone: '',
};
const listing: StoreListing = {
  locale: 'en-US', title: 'Shop', subtitle: 'Buy', shortDescription: '', description: 'All of it', keywords: 'shop', promotionalText: '', whatsNew: '',
  screenshots: ['https://cdn.example.com/1.png'], icon: '', featureGraphic: '', by: 'olga@acme.com', at, pushedAt: null,
};
const review: StoreReview = {
  id: 'r1', version: '1.4.0', build: 140, status: 'waiting', by: 'olga@acme.com', at,
  steps: [{ key: 'version', status: 'done', detail: 'Version 1.4.0 is ready.' }, { key: 'build', status: 'odd', detail: 'Apple is still processing it.' }],
};
const ios: StoreDetail = {
  app: { id: 'a1', name: 'Shop', platform: 'ios', identifier: 'com.acme.shop' }, settings, error: '', readAt: at, canManage: true,
  checklist: [stop, { key: 'version', label: 'Version', state: 'pass', detail: '1.4.0 can be edited.', fix: '' }], listings: [listing], reviews: [review, { ...review, id: 'r2', steps: [] }],
};
const android: StoreDetail = {
  app: { id: 'a2', name: 'Till', platform: 'android', identifier: 'com.acme.till' }, canManage: true, error: '', readAt: at, checklist: [], listings: [], reviews: [],
  settings: { ...settings, countries: 'all', territories: [], distribution: 'public', repo: '' },
};
const build = (id: string, values: Partial<AppBuild>): AppBuild => ({
  id, version: '1.4.0', number: 140, environment: 'production', status: 'built', by: 'olga@acme.com', at, identifier: null, commit: null, url: null, signingExpires: null, notes: null, ...values,
});
const builds = [build('b1', {}), build('b2', { environment: 'staging' }), build('b3', { status: 'failed' })];
const said = { message: 'Done.' };
const routes = {
  [`GET ${STATUS}`]: { items: rows }, [`GET ${IOS}`]: ios, [`GET ${DROID}`]: android, [`GET ${TECH}/apps/a1`]: { builds },
};

async function open(name: string, store: string, answers: Parameters<typeof mockApi>[0] = {}, session = options()) {
  const api = mockApi({ ...routes, ...answers });
  renderPage(<StoreStatus title="Store status" />, session);
  await press(await screen.findByRole('table', { name: 'Apps in the stores' }), `Open ${name} in ${store}`);
  const drawer = await screen.findByRole('dialog', { name });
  await within(drawer).findByRole('form', { name: 'Store settings' });
  return { api, drawer };
}

describe('Store status', () => {
  it('shows every app in its store with what stops it, and reads the stores again', async () => {
    const api = mockApi(routes);
    renderPage(<StoreStatus title="Store status" />, options());
    const table = await screen.findByRole('table', { name: 'Apps in the stores' });
    expect(within(table).getByText('READY_FOR_SALE')).toBeInTheDocument();
    expect(within(table).getAllByText('Screenshots')).toHaveLength(1);
    expect(within(table).getByText('Privacy')).toBeInTheDocument();
    expect(within(table).getByText('Ready, 2 to look at')).toBeInTheDocument();
    expect(within(table).getByText('Ready')).toBeInTheDocument();
    fill(document.body, 'Search apps', 'privacy');
    await waitFor(() => expect(within(table).queryByText('Till')).not.toBeInTheDocument());
    await press(document.body, 'Read the stores again');
    expect(await screen.findByText('The stores were read again.')).toBeInTheDocument();
    expect(api.to(`GET ${STATUS}`).some((c) => c.query.get('refresh') === 'true')).toBe(true);
  });

  it('names an app it cannot find in the list plainly', async () => {
    mockApi({ ...routes, [`GET ${TECH}/apps/zz/store`]: android });
    renderPage(<StoreStatus title="Store status" />, { ...options(), path: '/o/acme?app=zz' });
    await press(await screen.findByRole('dialog', { name: 'App' }), 'Close');
    await gone('App');
  });

  it('opens an App Store app on its checklist, countries, files and the custom app guide', async () => {
    const { api, drawer } = await open('Shop', 'App Store', { [`POST ${IOS}/availability`]: said, [`POST ${IOS}/assets-sync`]: said });
    expect(within(drawer).getByText(/1 things stop the next release/)).toBeInTheDocument();
    expect(within(drawer).getByText('Add screenshots in the listing.')).toBeInTheDocument();
    expect(within(drawer).getByText('Custom app guide')).toBeInTheDocument();
    expect(within(drawer).getByText('Sold only in USA, IND.')).toBeInTheDocument();
    expect(within(drawer).getByText(/acme\/shop, folder fastlane, branch main: fastlane's metadata\/<language>\/ and screenshots/)).toBeInTheDocument();
    await press(drawer, 'Read the store again');
    expect(await screen.findByText('The store was read again.')).toBeInTheDocument();
    await press(drawer, 'Push the countries to the App Store');
    expect(await screen.findAllByText('Done. The App Store has it.')).not.toHaveLength(0);
    expect(api.to(`POST ${IOS}/availability`)).toHaveLength(1);
    await press(drawer, 'Sync from the repository');
    await waitFor(() => expect(api.to(`POST ${IOS}/assets-sync`)).toHaveLength(1));
  });

  it('checks and saves the store settings', async () => {
    const { api, drawer } = await open('Shop', 'App Store', { [`PUT ${IOS}`]: { settings } });
    const form = within(drawer).getByRole('form', { name: 'Store settings' });
    fill(form, 'Countries', 'US');
    fill(form, 'Repository with the listing files', 'not a repo');
    fill(form, 'Folder', '../x y');
    fill(form, 'Branch', 'a b');
    fill(form, 'First name', 'Ana');
    fill(form, 'Email', 'nope');
    fill(form, 'Phone', '12');
    await press(form, 'Save');
    expect(await within(form).findByText('Use the codes of this store, like USA or IND for the App Store and US or IN for Google Play.')).toBeInTheDocument();
    expect(within(form).getByText('Name the repository like owner/repository.')).toBeInTheDocument();
    expect(within(form).getByText('Use a folder like fastlane or app/store.')).toBeInTheDocument();
    expect(within(form).getByText('Use a branch like main.')).toBeInTheDocument();
    expect(within(form).getByText('Fill in the whole App Review contact, or none of it.')).toBeInTheDocument();
    expect(within(form).getByText('Enter an email address like name@example.com.')).toBeInTheDocument();
    expect(within(form).getByText('Use a phone number with its country code, like +14155550100.')).toBeInTheDocument();
    fill(form, 'Countries', '');
    await waitFor(() => expect(within(form).getByText('Choose at least one country.')).toBeInTheDocument());
    fill(form, 'Countries', 'usa gbr');
    fill(form, 'Repository with the listing files', 'acme/shop');
    fill(form, 'Folder', 'fastlane');
    fill(form, 'Branch', 'main');
    fill(form, 'Last name', 'Ray');
    fill(form, 'Email', 'ana@acme.com');
    fill(form, 'Phone', '+14155550100');
    await pick(form, 'Who gets it', 'Anyone in the App Store');
    await press(form, 'Save');
    expect(await screen.findByText('Store settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${IOS}`)[0]?.body).toEqual({
      countries: 'only', territories: ['USA', 'GBR'], distribution: 'public', repo: 'acme/shop', path: 'fastlane', ref: 'main',
      contactFirstName: 'Ana', contactLastName: 'Ray', contactEmail: 'ana@acme.com', contactPhone: '+14155550100',
    });
  });

  it('writes a listing per language, removes one and pushes them to the store', async () => {
    const { api, drawer } = await open('Shop', 'App Store', {
      [`PUT ${IOS}/listings/de-DE`]: { listing }, [`PUT ${IOS}/listings/en-US`]: { listing }, [`DELETE ${IOS}/listings/en-US`]: { status: 204 }, [`POST ${IOS}/listings/push`]: said,
    });
    const table = within(drawer).getByRole('table', { name: 'Store listing' });
    expect(within(table).getByText('Not yet')).toBeInTheDocument();
    await press(drawer, 'Add a language');
    let dialog = await screen.findByRole('dialog', { name: 'Add a language' });
    fill(dialog, 'Language', 'German');
    fill(dialog, 'Name', 'x'.repeat(31));
    fill(dialog, 'Screenshots', 'http://a.png');
    await press(dialog, 'Save');
    expect(await within(dialog).findByText('Use a language like en-US.')).toBeInTheDocument();
    expect(within(dialog).getByText('Use at most 30 characters.')).toBeInTheDocument();
    expect(within(dialog).getByText('Use a picture address that starts with https://.')).toBeInTheDocument();
    fill(dialog, 'Screenshots', Array.from({ length: 11 }, (_, i) => `https://cdn.example.com/${i}.png`).join('\n'));
    await waitFor(() => expect(within(dialog).getByText('Use at most 10 screenshots.')).toBeInTheDocument());
    fill(dialog, 'Language', 'de-DE');
    fill(dialog, 'Name', 'Laden');
    fill(dialog, 'Subtitle', 'Kaufen');
    fill(dialog, 'Keywords', 'laden');
    fill(dialog, 'Promotional text', 'Neu');
    fill(dialog, 'Screenshots', 'https://cdn.example.com/1.png\n\n https://cdn.example.com/2.png ');
    await press(dialog, 'Save');
    expect(await screen.findByText('Listing saved.')).toBeInTheDocument();
    await gone('Add a language');
    expect(api.to(`PUT ${IOS}/listings/de-DE`)[0]?.body).toEqual({
      title: 'Laden', subtitle: 'Kaufen', shortDescription: '', description: '', keywords: 'laden', promotionalText: 'Neu', whatsNew: '',
      screenshots: ['https://cdn.example.com/1.png', 'https://cdn.example.com/2.png'], icon: '', featureGraphic: '',
    });
    await press(drawer, 'Change en-US');
    dialog = await screen.findByRole('dialog', { name: 'Change the en-US listing' });
    expect(within(dialog).getByLabelText('Language')).toBeDisabled();
    await press(dialog, 'Save');
    await gone('Change the en-US listing');
    expect(api.to(`PUT ${IOS}/listings/en-US`)[0]?.body).toMatchObject({ title: 'Shop', screenshots: ['https://cdn.example.com/1.png'] });
    await press(drawer, 'Change en-US');
    await press(await screen.findByRole('dialog', { name: 'Change the en-US listing' }), 'Cancel');
    await gone('Change the en-US listing');
    await press(drawer, 'Remove en-US');
    await press(await screen.findByRole('dialog', { name: 'Remove the en-US listing?' }), 'Cancel');
    await gone('Remove the en-US listing?');
    await press(drawer, 'Remove en-US');
    await press(await screen.findByRole('dialog', { name: 'Remove the en-US listing?' }), 'Remove');
    expect(await screen.findByText('The listing was removed.')).toBeInTheDocument();
    expect(api.to(`DELETE ${IOS}/listings/en-US`)).toHaveLength(1);
    await press(drawer, 'Push the listing to the store');
    expect(await screen.findByText('The listing is in the store.')).toBeInTheDocument();
  });

  it('sends a production build to App Review and shows each step', async () => {
    const { api, drawer } = await open('Shop', 'App Store', { [`POST ${IOS}/review`]: { message: 'Version 1.4.0 was sent to App Review.', review } });
    expect(within(drawer).getAllByText('Version 1.4.0 (140)')).toHaveLength(2);
    expect(within(drawer).getByText('Apple is still processing it.')).toBeInTheDocument();
    expect(within(drawer).getByText('odd')).toBeInTheDocument();
    expect(within(drawer).getByText('No step was taken.')).toBeInTheDocument();
    const form = within(drawer).getByRole('form', { name: 'Send to App Review' });
    await press(form, 'Send to App Review');
    expect(await within(form).findByText('Choose a build.')).toBeInTheDocument();
    await pick(form, 'Build', '1.4.0 (140)');
    expect(screen.queryByRole('option', { name: 'staging' })).not.toBeInTheDocument();
    await press(form, 'Send to App Review');
    expect(await screen.findByText('Version 1.4.0 was sent to App Review.')).toBeInTheDocument();
    expect(api.to(`POST ${IOS}/review`)[0]?.body).toEqual({ build: 'b1' });
  });

  it('opens a Google Play app with its own fields and no App Review', async () => {
    const { api, drawer } = await open('Till', 'Google Play', { [`PUT ${DROID}/listings/en-US`]: { listing } });
    expect(within(drawer).getByText(/Nothing stops the next release/)).toBeInTheDocument();
    expect(within(drawer).getByText('Sold in every country the store has.')).toBeInTheDocument();
    expect(within(drawer).getByText(/Play Console → Test and release/)).toBeInTheDocument();
    expect(within(drawer).getByText(/Name the repository in Store settings/)).toBeInTheDocument();
    expect(within(drawer).getByRole('button', { name: 'Sync from the repository' })).toBeDisabled();
    expect(within(drawer).getByRole('button', { name: 'Push the listing to the store' })).toBeDisabled();
    expect(within(drawer).getByText('No listing kept here yet.')).toBeInTheDocument();
    expect(within(drawer).queryByText('App Review')).not.toBeInTheDocument();
    const form = within(drawer).getByRole('form', { name: 'Store settings' });
    expect(within(form).queryByLabelText('Who gets it')).not.toBeInTheDocument();
    fill(form, 'Countries', 'USA');
    await press(form, 'Save');
    expect(await within(form).findByText(/Use the codes of this store/)).toBeInTheDocument();
    await press(drawer, 'Add a language');
    const dialog = await screen.findByRole('dialog', { name: 'Add a language' });
    fill(dialog, 'Language', 'en-US');
    fill(dialog, 'Title', 'Till');
    fill(dialog, 'Short description', 'Sell');
    fill(dialog, 'Icon', 'http://icon.png');
    await press(dialog, 'Save');
    expect(await within(dialog).findByText('Use a picture address that starts with https://.')).toBeInTheDocument();
    fill(dialog, 'Icon', 'https://cdn.example.com/icon.png');
    fill(dialog, 'Feature graphic', 'https://cdn.example.com/feature.png');
    await press(dialog, 'Save');
    await gone('Add a language');
    expect(api.to(`PUT ${DROID}/listings/en-US`)[0]?.body).toMatchObject({ title: 'Till', shortDescription: 'Sell', icon: 'https://cdn.example.com/icon.png', featureGraphic: 'https://cdn.example.com/feature.png' });
  });

  it('syncs the listing files of a Google Play app from its repository', async () => {
    const shown = { ...android, settings: { ...android.settings, repo: 'acme/till' }, listings: [{ ...listing, title: '', pushedAt: at }] };
    const { api, drawer } = await open('Till', 'Google Play', { [`GET ${DROID}`]: shown, [`POST ${DROID}/assets-sync`]: said });
    expect(within(drawer).getByText(/acme\/till, folder fastlane, branch main: fastlane's metadata\/android/)).toBeInTheDocument();
    expect(within(within(drawer).getByRole('table', { name: 'Store listing' })).getByText('—')).toBeInTheDocument();
    await press(drawer, 'Sync from the repository');
    expect(await screen.findAllByText('Done. Google Play has it.')).not.toHaveLength(0);
    expect(api.to(`POST ${DROID}/assets-sync`)).toHaveLength(1);
  });

  it('shows a member what the stores have without the buttons that change it', async () => {
    const { drawer } = await open('Shop', 'App Store', { [`GET ${IOS}`]: { ...ios, canManage: false }, [`GET ${TECH}/apps/a1`]: { status: 500, body: { error: 'Try later' } } }, options(member));
    expect(within(drawer).getByText('Only owners and admins change what the stores have.')).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Push the countries to the App Store' })).not.toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Change en-US' })).not.toBeInTheDocument();
    expect(within(drawer).queryByRole('form', { name: 'Send to App Review' })).not.toBeInTheDocument();
    expect(within(drawer).getByRole('button', { name: 'Save' })).toBeDisabled();
  });

  it('says why App Review has no builds to offer', async () => {
    const { drawer } = await open('Shop', 'App Store', { [`GET ${IOS}`]: { ...ios, reviews: [] }, [`GET ${TECH}/apps/a1`]: { status: 500, body: { error: 'Try later' } } });
    expect(await within(drawer).findByText('Try later')).toBeInTheDocument();
    expect(within(drawer).getByText('Nothing was sent to App Review yet.')).toBeInTheDocument();
  });
});

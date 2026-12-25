/** The setup forms (login pages, releases, integrations, records) as people use them: see accountForms.test.ts. */
import assert from 'node:assert/strict';
import test, { after, before } from 'node:test';
import type { IntegrationDef } from '../server/catalog/index.ts';
import type { IntegrationState } from '../server/integrations.ts';
import { DEFAULT_SETTINGS } from '../server/platform/loginPageRules.ts';
import type { ModuleField } from '../server/portals/types.ts';
import { openBrowser, refused, type Browser, type Replies } from './testBrowser.ts';

let b: Browser;
before(async () => { b = await openBrowser(); });
after(() => b.close());

const noop = () => undefined;
const choices = [{ value: 'new', label: 'New' }, { value: 'old', label: 'Old' }];

/** Saves a form with one field wrong: the message is on the page and the focus in the control it belongs to. */
async function focused(show: () => Promise<void>, save: string, message: string): Promise<void> {
  await show();
  await b.press(save);
  const line = await b.page.findByText(message);
  await b.waitFor(() => {
    const at = document.activeElement!;
    const control = line.parentElement!;
    assert.ok(at !== document.body && control.contains(at), `the focus is at "${message}", not at ${at.outerHTML.slice(0, 120)}`);
  });
}

const org = { slug: 'acme', name: 'Acme', logoUrl: null, termsUrl: '', privacyUrl: '' };
const loginPage = { org, settings: { ...DEFAULT_SETTINGS }, version: 1, imageUrl: null, imageDarkUrl: null, logoUrl: null, linkBase: 'https://app.example.com/login/', updatedAt: null, updatedBy: null };

test('a login page: its link, words, colour and contact', async () => {
  const path = '/platform/orgs/acme/login-page';
  await b.show('/src/components/platform/loginPage/LoginPageForm.tsx', 'LoginPageForm', { view: loginPage, onView: noop }, { answers: {
    [`GET ${path}/link`]: { slug: 'acme', available: true, message: null }, [`PUT ${path}`]: [refused('heading: Not allowed; panelTitle: Too long'), new Error('offline'), { ...loginPage, version: 2 }],
  } });
  await b.click(b.page.getByLabelText('Use this login page'));
  await b.press('Save changes');
  await b.page.findByText('Create the link before you switch the page on');
  await b.page.findByText('Nothing was saved. Check the marked fields.');
  await b.waitFor(() => b.hasFocus(b.page.getByRole('button', { name: 'Create link' })));
  await b.press('Create link');
  await b.waitFor(() => assert.equal((b.field('Link') as HTMLInputElement).value, 'acme'));
  await b.type('Link', 'ab');
  await b.type('Brand colour', 'red');
  await b.type('Help contact', 'help@');
  await b.press('Save changes');
  await b.wrong({ Link: 'Use at least 3 characters', 'Brand colour': 'Use a colour such as #4a1fb8', 'Help contact': 'Enter an email address or a link that starts with https://' });
  assert.deepEqual(b.sent, []);
  await b.type('Link', 'Acme-Team');
  await b.type('Brand colour', '#FFD400');
  await b.type('Help contact', 'help@acme.com');
  await b.press('Save changes');
  await b.sends('PUT', path, { ...DEFAULT_SETTINGS, enabled: true, slug: 'acme-team', brandColor: '#ffd400', support: 'mailto:help@acme.com', version: 1 });
  await b.wrong({ 'Title on the picture': 'Too long', Heading: 'Not allowed' });
  await b.press('Save changes');
  await b.page.findByText(/Could not reach the server\. Your changes are still here/);
  await b.press('Save changes');
  await b.waitFor(() => assert.equal(b.sent.length, 3));
});

test('the standard login page, and the look of one portal', async () => {
  const standard = { settings: { imageAlt: '', imageSide: 'left', panelTitle: '', panelText: '' }, version: 0, imageUrl: null, imageDarkUrl: null };
  await b.show('/src/components/platform/loginPage/StandardPageForm.tsx', 'StandardPageForm', { view: standard, onView: noop });
  await b.type('Title on the picture', 'x'.repeat(61));
  await b.press('Save changes');
  await b.wrong({ 'Title on the picture': 'Use 60 characters or fewer' });

  const look = { portal: { id: 'crm', name: 'CRM' }, settings: { heading: '', text: '', panelTitle: '', panelText: '', imageAlt: '', brandColor: '' }, version: 0, imageUrl: null };
  await b.show('/src/pages/PortalLooks.tsx', 'PortalLooksPage', { back: '/my-organizations' }, { answers: {
    'GET /platform/orgs//login-page': loginPage, 'GET /platform/orgs//login-page/portals': { portals: [{ id: 'crm', name: 'CRM', changed: false }], pageOn: true, fromPortals: false },
    'GET /platform/orgs//login-page/portals/crm': look,
  } });
  await b.page.findByLabelText('Colour');
  await b.type('Colour', 'red');
  await b.press('Save changes');
  await b.wrong({ Colour: 'Use a colour such as #4a1fb8' });
});

test('the release settings of an app', async () => {
  const defaults = { iosBundleId: 'com.acme.app', androidPackage: 'com.acme.app', githubRepo: 'acme/apps', branch: 'main', slackChannelId: '' };
  const view = { config: null, defaults, integrations: {}, history: [] };
  await b.show('/src/components/release/ReleaseSettings.tsx', 'ReleaseSettings', { projectId: 'p1', view, onSaved: noop }, { answers: {
    'PUT /projects/p1/release': [refused('slackChannelId: Not found; branch: No such branch'), refused('Busy', 503), view],
  } });
  const SLACK = 'Slack channel ID (optional)';
  const SLACK_WRONG = 'Enter a channel ID such as C0123456789, or leave it blank to use the default';
  await b.type('Android package', 'app');
  await b.type('GitHub repository', 'acme');
  await b.type(SLACK, 'x');
  await b.press('Save settings');
  await b.wrong({ 'Android package': 'Use reverse-domain form, for example com.example.petcare', 'GitHub repository': 'Enter owner/repository', [SLACK]: SLACK_WRONG });
  await b.type('Android package', 'com.acme.app');
  await b.type('GitHub repository', 'acme/apps');
  await b.press('Save settings');
  await b.wrong({ [SLACK]: SLACK_WRONG });
  await b.type(SLACK, '');
  await b.press('Save settings');
  await b.sends('PUT', '/projects/p1/release', defaults);
  await b.wrong({ 'Release branch': 'No such branch', [SLACK]: 'Not found' });
  await b.press('Save settings');
  await b.page.findByText('Busy');
  await b.press('Save settings');
  await b.page.findByText('Release settings saved.');
});

test('a Slack channel picked from the workspace', async () => {
  const defaults = { iosBundleId: 'com.acme.app', androidPackage: 'com.acme.app', githubRepo: 'acme/apps', branch: 'main', slackChannelId: 'C0123456789' };
  const channels = [{ id: 'C0123456789', name: 'builds', isPrivate: false, isMember: true }];
  await focused(() => b.show('/src/components/release/ReleaseSettings.tsx', 'ReleaseSettings', { projectId: 'p1', view: { config: null, defaults, integrations: {}, history: [] }, onSaved: noop }, {
    answers: { 'GET /slack/channels': [channels], 'PUT /projects/p1/release': refused('slackChannelId: Not found') },
  }), 'Save settings', 'Not found');
});

test('a record: every kind of field shows what is wrong with it and takes the focus', async () => {
  const show = (fields: ModuleField[], answers: Replies = {}, onSaved: (record: unknown) => void = noop) =>
    b.show('/src/components/portal/RecordDialog.tsx', 'RecordDialog', { module: { id: 'leads', singular: 'Lead', fields }, basePath: '/m', record: null, onSaved, onClose: noop }, { answers });
  const cases: Array<[ModuleField['type'], string]> = [
    ['text', 'Enter thing'], ['longtext', 'Enter thing'], ['secret', 'Enter thing'], ['currency', 'Enter thing'], ['select', 'Choose thing'], ['multiselect', 'Choose at least one thing'],
    ['tags', 'Choose at least one thing'], ['date', 'Enter thing'], ['datetime', 'Enter thing'],
  ];
  for (const [type, message] of cases) await focused(() => show([{ key: 'it', label: 'Thing', type, required: true, options: choices }]), 'Save', message);

  const fields: ModuleField[] = [{ key: 'name', label: 'Name', type: 'text', required: true }, { key: 'value', label: 'Value', type: 'currency' }, { key: 'active', label: 'Active', type: 'boolean' }];
  let saved: unknown;
  await show(fields, { 'POST /m': [refused('active: Choose yes or no; value: Too much'), refused('Busy', 503), { id: 'r1' }] }, (record) => { saved = record; });
  await b.type('Value (optional)', 'abc');
  await b.press('Save');
  await b.wrong({ Name: 'Enter name', 'Value (optional)': 'Enter a number' });
  await b.type('Name', ' Acme ');
  await b.type('Value (optional)', '1,200.5');
  await b.press('Save');
  await b.sends('POST', '/m', { values: { name: 'Acme', value: 1200.5, active: false } });
  await b.wrong({ 'Value (optional)': 'Too much' });
  await b.press('Save');
  await b.page.findByText('Busy');
  await b.press('Save');
  await b.waitFor(() => assert.deepEqual(saved, { id: 'r1' }));
});

test('an integration: settings, choices and DNS records', async () => {
  const help = 'Help.';
  const def = {
    id: 'demo', name: 'Demo',
    fields: [
      { key: 'site', label: 'Site', type: 'url', required: true, help }, { key: 'kind', label: 'Kind', type: 'select', required: true, options: choices, help },
      { key: 'live', label: 'Live', type: 'boolean', help, defaultValue: 'false' }, { key: 'key', label: 'Key', type: 'secret', required: true, help },
      { key: 'records', label: 'Records', type: 'records', help, defaultValue: '[]' },
    ],
  } as unknown as IntegrationDef;
  const state = (values?: Record<string, string>) => ({ id: 'demo', envs: values ? { staging: { configured: false, values, secrets: {} } } : {}, global: null }) as unknown as IntegrationState;
  const show = (values?: Record<string, string>, answers: Replies = {}) =>
    b.show('/src/components/integrations/EnvForm.tsx', 'EnvForm', { def, target: { scope: 'global' }, state: state(values), env: 'staging', onChange: noop }, { answers });
  await focused(() => show(), 'Save staging', 'Enter site');
  assert.ok(b.page.getByText('Enter kind'));
  const good = { site: 'https://a.co', kind: 'new', live: 'true', records: '[]' };
  await focused(() => show({ ...good, kind: '' }), 'Save staging', 'Enter kind');
  await focused(() => show({ ...good, records: JSON.stringify([{ type: 'A', name: 'a.co', content: 'x', proxied: false }]) }), 'Save staging', 'Record 1: Enter an IPv4 address');
  const group = b.page.getByRole('group', { name: 'Records' });
  b.hasFocus(group);
  assert.equal(b.messageOf(group), 'Record 1: Enter an IPv4 address');

  await show(good, { 'PUT /integrations/demo/env/staging': [refused('key: Not a key; live: Choose yes or no'), refused('Busy', 503), state(good)] });
  await b.type('Key', ' k ');
  await b.press('Save staging');
  await b.sends('PUT', '/integrations/demo/env/staging', { ...good, key: 'k' });
  // The switch comes first on the page.
  await b.waitFor(() => b.hasFocus(b.page.getByLabelText('Live')));
  assert.equal(b.messageOf(b.field('Key')), 'Not a key');
  await b.press('Save staging');
  await b.page.findByText('Busy');
  await b.press('Save staging');
  await b.page.findByText(/settings saved and encrypted/);
});

test('a long record form folds optional fields away, and closing it asks before input is lost', async () => {
  const fields: ModuleField[] = [
    { key: 'name', label: 'Name', type: 'text' }, { key: 'email', label: 'Email', type: 'email', required: true }, { key: 'due', label: 'Due', type: 'date' },
    { key: 'notes', label: 'Notes', type: 'longtext' }, { key: 'city', label: 'City', type: 'text' }, { key: 'active', label: 'Active', type: 'boolean' },
  ];
  let closed = 0;
  await b.show('/src/components/portal/RecordDialog.tsx', 'RecordDialog', { module: { id: 'leads', singular: 'Lead', titleField: 'name', fields }, basePath: '/m', record: null, onSaved: noop, onClose: () => { closed += 1; } });
  for (const title of ['Dates', 'Notes', 'More options']) assert.equal(b.page.getByRole('button', { name: title }).getAttribute('aria-expanded'), 'false', title);
  await b.press('Cancel');
  assert.equal(closed, 1);
  await b.type('Name (optional)', 'Acme');
  await b.press('Close');
  await b.press('No, keep editing');
  assert.equal(closed, 1);
  await b.waitFor(() => assert.ok(!b.page.queryByText('Close without saving?')));
  await b.press('Cancel');
  await b.press('Yes, close');
  assert.equal(closed, 2);
});

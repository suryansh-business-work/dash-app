import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { settingsOf, START } from '../../main/test/answers.ts';
import { momentOf } from '../format.ts';
import { failure, open } from '../test/app.tsx';

const CONSENT = { version: 'c1', title: 'x', text: 'y', facts: [], accepted: true, acceptedAt: 1 };

async function openSettings(change: Parameters<typeof open>[0] = {}) {
  const view = await open(change);
  await view.go('Settings');
  return view;
}

describe('settings', () => {
  it('saves each choice at once', async () => {
    const { user, press, sent, reply } = await openSettings();
    await press('Dark');
    await press('As a ring');
    await press('As a bar');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Window' }), '80% solid');
    for (const name of ['Sound with every screenshot', 'Start with the computer', 'Go on when the window is closed', 'Download updates by itself']) await user.click(screen.getByRole('switch', { name }));
    expect(sent('prefs.set')).toEqual([{ theme: 'dark' }, { progress: 'ring' }, { opacity: 80 }, { sound: false }, { openAtLogin: true }, { background: false }, { autoUpdate: false }]);
    reply('prefs.set', failure('It could not be saved.'));
    await press('Light');
    expect(within(screen.getByRole('region', { name: 'Look and sound' })).getByRole('alert')).toHaveTextContent('It could not be saved.');
  });

  it('has no see-through window under Linux, where it does nothing', async () => {
    await openSettings({ platform: 'linux' });
    expect(screen.queryByRole('combobox', { name: 'Window' })).not.toBeInTheDocument();
  });

  it('sets the time zone, or the one of the computer', async () => {
    const { user, sent, reply } = await openSettings();
    const zone = screen.getByRole('combobox', { name: 'Time zone' });
    expect(zone).toHaveValue('UTC');
    await user.selectOptions(zone, 'Asia/Tokyo');
    reply('timeZone.set', failure('There is no connection.'));
    await user.selectOptions(zone, '');
    expect(sent('timeZone.set')).toEqual([{ timeZone: 'Asia/Tokyo' }, { timeZone: '' }]);
    expect(within(screen.getByRole('region', { name: 'This computer' })).getByRole('alert')).toHaveTextContent('There is no connection.');
  });

  it('looks for updates and tells what is new', async () => {
    const { press, sent, update, reply } = await openSettings();
    const updates = screen.getByRole('region', { name: 'Updates' });
    expect(updates).toHaveTextContent('Version 1.0.0');
    expect(updates).not.toHaveTextContent('You have the newest version.');
    await press('Look for updates');
    expect(sent('update.check')).toHaveLength(1);
    await update({ update: { checkedAt: START } });
    expect(updates.textContent).toContain(`Last looked at ${momentOf(START)}You have the newest version.`);
    await update({ update: { status: 'available', version: '2.0.0', notes: 'Faster.' } });
    expect(updates).toHaveTextContent('What is newFaster.');
    reply('update.check', failure('The server is busy.'));
    await press('Look for updates');
    expect(updates).toHaveTextContent('The server is busy.');
  });

  it('says what the organization set', async () => {
    const { update } = await openSettings();
    const rules = () => within(screen.getByRole('region', { name: 'What your organization set' })).getAllByRole('listitem').map((item) => item.textContent);
    expect(rules()).toEqual(['Time is kept in pieces of 10 minutes.', 'No screenshots.', 'The names of windows are recorded.']);
    await update({ settings: settingsOf({ screenshots: { perInterval: 2, blur: true }, webcam: { enabled: true }, location: { enabled: true }, windowTitles: false }) });
    expect(rules()).toEqual([
      'Time is kept in pieces of 10 minutes.', '2 screenshots in each piece, at most 1280 pixels wide.', 'Screenshots are blurred before they leave this computer.', 'The names of windows are not recorded, only the app.',
      'A small photo from your camera is put into a corner of each screenshot.', 'Your location is recorded while you track.',
    ]);
    await update({ permissions: [{ kind: 'screen', state: 'granted' }] });
    expect(screen.getByRole('region', { name: 'What your system allows' })).toHaveTextContent('Allowed');
  });

  it('withdraws consent and signs out, both after asking', async () => {
    const { press, sent, update } = await openSettings({ consent: CONSENT });
    expect(screen.getByText('Signed in as Ana Silva at Acme')).toBeInTheDocument();
    await press('Withdraw consent');
    expect(screen.getByRole('alertdialog', { name: 'Withdraw your consent?' })).toHaveAccessibleDescription(/Recording stops at once/);
    await press('Cancel');
    expect(sent('consent.answer')).toEqual([]);
    await press('Withdraw consent');
    await press('Withdraw consent');
    expect(sent('consent.answer')).toEqual([{ version: 'c1', answer: 'withdraw', name: '' }]);
    await press('Sign out');
    await press('Sign out');
    expect(sent('signOut')).toHaveLength(1);
    await update({ consent: null, account: { person: { email: 'ana@acme.example', name: '', timeZone: 'UTC' }, org: { slug: 'acme', name: 'Acme' } } });
    expect(screen.queryByRole('button', { name: 'Withdraw consent' })).not.toBeInTheDocument();
    expect(screen.getByText('Signed in as ana@acme.example at Acme')).toBeInTheDocument();
  });

  it('opens the portal', async () => {
    const { press, calls, reply } = await openSettings();
    reply('open', failure('There is no browser.'));
    await press('Open the portal');
    expect(calls.at(-1)).toEqual(['open', { what: 'portal' }]);
    expect(screen.getByRole('alert')).toHaveTextContent('There is no browser.');
  });
});

import { act, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { Permission } from '../../shared/state.ts';
import { settingsOf } from '../../main/test/answers.ts';
import { expectAccessible, failure, open } from '../test/app.tsx';

const CONSENT = { version: 'c2', title: 'How we track time', text: 'We record your time.\nNothing else.', facts: [{ key: 'keys', text: 'How many keys, never which.' }], accepted: false, acceptedAt: null };

describe('before the server answered', () => {
  it('says that it waits, that there is no connection, and lets the person out', async () => {
    const { update, press, reply } = await open({ phase: 'waiting' });
    expect(screen.getByRole('status')).toHaveTextContent('Loading…');
    await update({ online: false });
    expect(screen.getByRole('alert')).toHaveTextContent('The server cannot be reached.');
    await expectAccessible();
    reply('signOut', failure('That did not work.'));
    await press('Sign out');
    expect(screen.getByText('That did not work.')).toBeInTheDocument();
  });
});

describe('consent', () => {
  it('shows the words of the organization and sends the answer', async () => {
    const { press, sent } = await open({ phase: 'consent', consent: CONSENT });
    expect(screen.getByRole('heading', { level: 1, name: 'How we track time' })).toBeInTheDocument();
    expect(screen.getByText(/We record your time/)).toBeInTheDocument();
    expect(screen.getByRole('listitem')).toHaveTextContent('How many keys, never which.');
    expect(screen.getByText('Please read this. Nothing is recorded until you agree.')).toBeInTheDocument();
    await expectAccessible();
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    expect(screen.getByText('If you do not agree, you are signed out.')).toBeInTheDocument();
    await press('I do not agree');
    await press('I agree');
    expect(sent('consent.answer')).toEqual([{ version: 'c2', answer: 'decline', name: '' }, { version: 'c2', answer: 'accept', name: '' }]);
  });

  it('asks for the full name where a yes needs one, not for a no', async () => {
    const { user, press, sent, reply } = await open({ phase: 'consent', consent: CONSENT, settings: settingsOf({ consentName: true }) });
    const name = screen.getByRole('textbox', { name: 'Your full name' });
    expect(name).toHaveAccessibleDescription('It is kept with your answer, as your signature.');
    await expectAccessible();
    await press('I agree');
    expect(await screen.findByRole('alert')).toHaveTextContent('Type your full name');
    expect(sent('consent.answer')).toEqual([]);
    reply('consent.answer', failure('Check the fields.', { name: 'This is not your name.' }));
    await user.type(name, ' Ana Silva ');
    await press('I agree');
    expect(await screen.findByRole('alert')).toHaveTextContent('This is not your name.');
    await press('I do not agree');
    expect(sent('consent.answer')).toEqual([{ version: 'c2', answer: 'accept', name: 'Ana Silva' }, { version: 'c2', answer: 'decline', name: '' }]);
  });

  it('says when the text changed while it was read, and any other failure', async () => {
    const { press, reply } = await open({ phase: 'consent', consent: CONSENT });
    reply('consent.answer', failure('x', {}, 'consent-changed'));
    await press('I agree');
    expect(screen.getByRole('alert')).toHaveTextContent('The text changed while you were reading.');
    reply('consent.answer', failure('There is no connection.'));
    await press('I do not agree');
    expect(screen.getByRole('alert')).toHaveTextContent('There is no connection.');
    reply('consent.answer', failure('Try later.'));
    await press('I agree');
    expect(screen.getByRole('alert')).toHaveTextContent('Try later.');
  });
});

describe('what the system must allow', () => {
  const permissions: Permission[] = [{ kind: 'screen', state: 'missing' }, { kind: 'accessibility', state: 'granted' }, { kind: 'camera', state: 'unknown' }];

  it('is asked once, with the way to each setting', async () => {
    const { press, sent, reply, update, calls } = await open({ platform: 'darwin', permissions });
    const [screenRight, accessibility, camera] = screen.getAllByRole('listitem');
    expect(screenRight).toHaveTextContent('Not allowed yet');
    expect(within(accessibility!).queryByRole('button')).not.toBeInTheDocument();
    expect(camera).toHaveTextContent('Your system will ask');
    await expectAccessible();
    await press('Open the setting: Camera');
    expect(sent('permission.open')).toEqual([{ kind: 'camera' }]);
    reply('permission.open', failure('It did not open.'));
    await press('Open the setting: Screen recording');
    expect(screen.getByRole('alert')).toHaveTextContent('It did not open.');
    reply('permission.check', failure('no'));
    await press('Check again');
    await act(async () => window.dispatchEvent(new Event('focus')));
    expect(sent('permission.check')).toHaveLength(2);
    expect(screen.getByText(/Your time is still recorded. What is not allowed stays empty./)).toBeInTheDocument();
    await press('Continue without');
    expect(screen.getByRole('heading', { level: 1, name: 'Today' })).toBeInTheDocument();
    const before = calls.length;
    await act(async () => window.dispatchEvent(new Event('focus')));
    expect(calls).toHaveLength(before);
    await update({ permissions: [{ kind: 'accessibility', state: 'missing' }] });
    expect(screen.getByRole('heading', { level: 1, name: 'What your system must allow' })).toBeInTheDocument();
    await update({ permissions: [{ kind: 'accessibility', state: 'granted' }] });
    expect(screen.getByRole('heading', { level: 1, name: 'Today' })).toBeInTheDocument();
  });

  it('is not asked again after a restart', async () => {
    const first = await open({ permissions });
    await first.press('Continue without');
    first.unmount();
    await open({ permissions });
    expect(screen.getByRole('heading', { level: 1, name: 'Today' })).toBeInTheDocument();
  });

  it('has no setting to open under Linux', async () => {
    await open({ platform: 'linux', permissions });
    expect(screen.getByText(/under Wayland/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Open the setting/ })).not.toBeInTheDocument();
  });
});

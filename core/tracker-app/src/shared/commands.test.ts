import { describe, expect, it } from 'vitest';
import { forms, isCommand, schemas, type Command } from './commands.ts';

const ID = '6f1c2f5a-1111-4222-8333-444455556666';
const ok = (command: Command, payload?: unknown) => schemas[command].isValidSync(payload, { strict: true });

describe('what a window may send', () => {
  it('knows its commands by name only', () => {
    expect(isCommand('record.start')).toBe(true);
    for (const name of ['toString', '__proto__', 'constructor', 'fs.read', '', null, 3, {}]) expect(isCommand(name)).toBe(false);
  });

  it.each<[Command, unknown]>([
    ['look.find', { link: '' }], ['look.find', { link: 'acme-1' }], ['signIn.start', undefined], ['consent.answer', { version: 'c1', answer: 'accept', name: '' }],
    ['record.start', { project: null, task: null, note: '' }], ['record.start', { project: 'p1', task: 't1', note: 'x' }], ['presence.set', { state: 'lunch', note: '' }],
    ['timeZone.set', { timeZone: '' }], ['time.days', { from: '2026-09-01', to: '2026-09-30' }], ['shot.delete', { id: ID }],
    ['claims.add', { id: ID, day: '2026-09-21', from: '14:30', minutes: 45, reason: 'meeting', project: null, task: null, note: 'Visit' }], ['messages.send', { id: ID, text: 'Hello' }],
    ['prefs.set', { theme: 'dark' }], ['prefs.set', { sound: false, openAtLogin: true }], ['open', { what: 'portal' }], ['closing.answer', { answer: 'quit' }], ['permission.open', { kind: 'camera' }],
  ])('takes %s with %j', (command, payload) => {
    expect(ok(command, payload)).toBe(true);
  });

  it.each<[Command, unknown]>([
    ['look.find', { link: '../x' }], ['look.find', {}], ['consent.answer', { version: 'c1', answer: 'accept', name: 'x'.repeat(121) }], ['signIn.start', { anything: 1 }], ['record.start', { project: null, task: null }], ['record.start', { project: null, task: null, note: 5 }],
    ['record.start', { project: null, task: null, note: 'x'.repeat(501) }], ['record.start', { project: null, task: null, note: '', typed: 'abc' }], ['time.day', { day: '2026-09-21/../..' }],
    ['shot.delete', { id: '../../x' }], ['claims.add', { id: ID, day: '2026-09-21', from: '25:00', minutes: 45, reason: 'meeting', project: null, task: null, note: 'Visit' }],
    ['claims.add', { id: ID, day: '2026-09-21', from: '', minutes: '45', reason: 'meeting', project: null, task: null, note: 'Visit' }], ['messages.send', { id: ID, text: '' }],
    ['messages.read', { upTo: '1' }], ['prefs.set', { theme: 'pink' }], ['prefs.set', { login: 'other' }], ['open', { what: 'https://example.com' }], ['open', null], ['closing.answer', 'quit'],
  ])('refuses %s with %j', (command, payload) => {
    expect(ok(command, payload)).toBe(false);
  });
});

describe('forms', () => {
  const problems = (schema: { validateSync: (value: unknown, options: object) => unknown }, value: unknown): string[] => {
    try {
      schema.validateSync(value, { abortEarly: false });
      return [];
    } catch (error) {
      return (error as { inner: { path: string }[] }).inner.map(({ path }) => path).toSorted();
    }
  };
  const claim = forms.claim('2026-09-01', '2026-09-21', 'September 1', 'September 21');
  const good = { day: '2026-09-21', from: '', minutes: '45', reason: 'meeting', project: '', task: '', note: ' Visit ' };

  it('turns what is typed into what is sent', () => {
    expect(claim.validateSync(good)).toEqual({ ...good, minutes: 45, note: 'Visit' });
    expect(forms.link().validateSync({ link: ' Acme ' })).toEqual({ link: 'acme' });
    expect(forms.work().validateSync({ project: '', task: '', note: '  x ' })).toEqual({ project: '', task: '', note: 'x' });
  });

  it('names every wrong field', () => {
    expect(problems(claim, { ...good, day: '2026-08-31', from: '9:00', minutes: '1.5', reason: '', note: 'ab' })).toEqual(['day', 'from', 'minutes', 'note', 'reason']);
    for (const minutes of ['', 'ten', '0', '961']) expect(new Set(problems(claim, { ...good, minutes }))).toEqual(new Set(['minutes']));
    expect(new Set(problems(claim, { ...good, day: '' }))).toEqual(new Set(['day']));
    expect(problems(claim, { ...good, day: '2026-09-22' })).toEqual(['day']);
    expect(problems(forms.link(), { link: 'a b' })).toEqual(['link']);
    expect(problems(forms.work(), { note: 'x'.repeat(501) })).toEqual(['note']);
    expect(problems(forms.presence(), { state: 'working', note: 'x'.repeat(141) })).toEqual(['note']);
    expect(problems(forms.consent(false), { name: '' })).toEqual([]);
    for (const name of ['', ' A ', 'x'.repeat(121)]) expect(problems(forms.consent(true), { name })).toEqual(['name']);
    expect(problems(forms.message(), { text: '   ' })).toEqual(['text']);
    expect(problems(forms.message(), { text: 'x'.repeat(2001) })).toEqual(['text']);
  });
});

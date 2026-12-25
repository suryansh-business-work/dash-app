import { checkForm } from '@dashapp/platform-ui/testing';
import { describe, expect, it } from 'vitest';
import { clock, lengthOf } from './notetakerParts.tsx';
import { meetingSchema, notesSchema, notetakerSettingsSchema, sharingSchema, speakerSchema, wordsSchema } from './notetakerSchemas.ts';

const errors = (...form: Parameters<typeof checkForm>) => checkForm(...form).errors;

const meet = { how: 'meet', title: 'Planning', meetUrl: 'https://meet.google.com/abc-defg-hij', when: 'now', startsAt: '', language: 'mixed', use: 'general', guests: '', consent: true, text: '', fileName: '' };
const words = { ...meet, how: 'words', meetUrl: '', consent: false, text: 'Asha: Hello' };

describe('the forms of the note taker', () => {
  it('books a meeting only with a Google Meet link and the word that everyone knows', () => {
    expect(errors(meetingSchema, meet)).toEqual({});
    expect(errors(meetingSchema, { ...meet, title: ' ', meetUrl: '', consent: false })).toEqual({
      title: 'Name the meeting.', meetUrl: 'Paste the Google Meet link.', consent: 'Confirm that everyone in the meeting has been told it is recorded.',
    });
    expect(errors(meetingSchema, { ...meet, meetUrl: 'https://zoom.us/j/1' })).toEqual({ meetUrl: 'Use a Google Meet link, like https://meet.google.com/abc-defg-hij.' });
    expect(errors(meetingSchema, { ...meet, meetUrl: 'https://meet.google.com/abc-defg-hij?authuser=1' })).toEqual({});
  });

  it('reads who was invited from the addresses typed', () => {
    expect(checkForm(meetingSchema, { ...meet, guests: 'ravi@blue.in, asha@blue.in' }).value).toMatchObject({ guests: ['ravi@blue.in', 'asha@blue.in'] });
    expect(errors(meetingSchema, { ...meet, guests: 'ravi' })).toEqual({ guests: 'Enter email addresses separated by commas or lines.' });
  });

  it('needs a time only for a meeting booked for later', () => {
    expect(errors(meetingSchema, { ...meet, when: 'later' })).toEqual({ startsAt: 'Choose the date and time.' });
    expect(errors(meetingSchema, { ...meet, when: 'later', startsAt: '2026-12-30T10:30' })).toEqual({});
  });

  it('needs the words, and not too many, only for a meeting that is over', () => {
    expect(errors(meetingSchema, words)).toEqual({});
    expect(errors(meetingSchema, { ...words, text: '  ' })).toEqual({ text: 'Paste the words of the meeting, or choose a file.' });
    expect(errors(meetingSchema, { ...words, text: 'x'.repeat(200_001) })).toEqual({ text: 'Use 200000 characters at most.' });
    expect(errors(wordsSchema, { text: '', fileName: '' })).toEqual({ text: 'Paste the words of the meeting, or choose a file.' });
    expect(errors(wordsSchema, { text: 'x'.repeat(200_001), fileName: '' })).toEqual({ text: 'Use 200000 characters at most.' });
    expect(errors(wordsSchema, { text: 'Hello', fileName: 'a.txt' })).toEqual({});
  });

  it('turns the notes as typed into the notes as saved', () => {
    const typed = {
      summary: ' All agreed. ', actionItems: [{ text: ' Send it ', owner: '', due: '', done: false }], decisions: 'One\n\n Two ', requirements: '', objections: '', commitments: '',
      completedWork: '', outputs: '', blockers: 'A blocker', followUps: '',
    };
    expect(checkForm(notesSchema, typed).value).toEqual({
      summary: 'All agreed.', actionItems: [{ text: 'Send it', owner: '', due: '', done: false }], decisions: ['One', 'Two'], requirements: [], objections: [], commitments: [],
      completedWork: [], outputs: [], blockers: ['A blocker'], followUps: [],
    });
    expect(errors(notesSchema, { ...typed, decisions: 'x'.repeat(601) })).toEqual({ decisions: 'Keep each point to 600 characters.' });
    expect(errors(notesSchema, { ...typed, followUps: Array.from({ length: 61 }, () => 'a').join('\n') })).toEqual({ followUps: 'Use 60 follow-ups at most.' });
    expect(errors(notesSchema, { ...typed, actionItems: [{ text: ' ', owner: '', due: '', done: false }] })).toEqual({ 'actionItems.0.text': 'Say what needs doing.' });
    expect(errors(notesSchema, { ...typed, actionItems: [{ text: 'x'.repeat(601), owner: '', due: '', done: false }] })).toEqual({ 'actionItems.0.text': 'Keep it to 600 characters.' });
    expect(errors(notesSchema, { ...typed, actionItems: Array.from({ length: 61 }, () => ({ text: 'a', owner: '', due: '', done: false })) })).toEqual({ actionItems: 'Use 60 action items at most.' });
  });

  it('holds the settings to their limits', () => {
    const settings = {
      enabled: true, allowSharing: true, calendarJoin: false, botName: 'Note Taker', defaultLanguage: 'mixed', consentMessage: '', maxMinutes: '120', segmentSeconds: '300', aloneMinutes: '5', maxQueue: '20',
      audioRetentionHours: '0', transcriptRetentionDays: '180', viewerEmails: 'a@b.co, c@d.co',
    };
    expect(checkForm(notetakerSettingsSchema, settings).value).toMatchObject({ maxMinutes: 120, viewerEmails: ['a@b.co', 'c@d.co'] });
    expect(errors(notetakerSettingsSchema, { ...settings, viewerEmails: Array.from({ length: 51 }, (_, i) => `p${i}@x.co`).join(' ') })).toEqual({ viewerEmails: 'Name 50 people at most.' });
  });

  it('turns the people a meeting is shared with into a list of addresses, at most twenty', () => {
    expect(checkForm(sharingSchema, { emails: 'a@b.co, c@d.co\nE@f.co ' }).value).toEqual({ emails: ['a@b.co', 'c@d.co', 'E@f.co'] });
    expect(checkForm(sharingSchema, { emails: '' }).value).toEqual({ emails: [] });
    expect(errors(sharingSchema, { emails: 'nobody' })).toEqual({ emails: 'Enter email addresses separated by commas or lines.' });
    expect(errors(sharingSchema, { emails: Array.from({ length: 21 }, (_, i) => `p${i}@x.co`).join(' ') })).toEqual({ emails: 'Share with 20 people at most.' });
  });

  it('asks for a name for a speaker, not too long', () => {
    expect(checkForm(speakerSchema, { to: ' Ravi Kumar ' }).value).toEqual({ to: 'Ravi Kumar' });
    expect(errors(speakerSchema, { to: '  ' })).toEqual({ to: 'Give the speaker a name.' });
    expect(Object.keys(errors(speakerSchema, { to: 'x'.repeat(61) }))).toEqual(['to']);
  });

  it('writes lengths and times the way people say them', () => {
    expect([0, 20, 610, 3600, 3900, 7500].map(lengthOf)).toEqual(['—', '1 min', '10 min', '1 h 0 min', '1 h 5 min', '2 h 5 min']);
    expect([null, 0, 5000, 65_000, 3_725_000, 36_000_000].map(clock)).toEqual(['', '0:00', '0:05', '1:05', '1:02:05', '10:00:00']);
  });
});

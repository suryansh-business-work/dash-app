/** Sessions, paths and sample answers of the Tech API for the page tests. */
import type { PortalDefinition } from '@dashapp/platform-ui';
import { sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, vi } from 'vitest';
import portal from '../../portal.json';
import type { NoteTakerRules } from './api.ts';

export const definition = portal as PortalDefinition;
export const owner = sessionAs('tech', 'owner', 'olga@acme.com');
export const member = sessionAs('tech', 'member', 'dev@acme.com');
export const TECH = '/api/o/acme/tech';
export const M = '/api/o/acme/m';
export const emptyPage = { items: [], total: 0, page: 1, pageSize: 25 };
/** What the meetings of a record answer when none was held. */
export const noMeetings = { items: [], requests: [], openItems: 0 };
export const options = (session = owner) => ({ session, definition });

/** A clipboard that remembers what was copied. */
export function clipboard() {
  const write = vi.fn((_text: string) => Promise.resolve());
  Object.defineProperty(navigator, 'clipboard', { value: { writeText: write }, configurable: true });
  return write;
}

/** Types `value` into the field called `label`, all at once. */
export const fill = (place: HTMLElement, label: string, value: string) => fireEvent.change(within(place).getByLabelText(label), { target: { value } });

/** Chooses `option` in the list called `label`. */
export async function pick(place: HTMLElement, label: string, option: string) {
  await userEvent.click(within(place).getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
  await waitFor(() => expect(screen.queryByRole('listbox')).not.toBeInTheDocument());
}

/** Presses a button once it can be pressed. */
export async function press(place: HTMLElement, name: string) {
  await waitFor(() => expect(within(place).getByRole('button', { name })).toBeEnabled());
  await userEvent.click(within(place).getByRole('button', { name }));
}

/** Waits until the dialog (or every dialog) is gone. */
export const gone = (name?: string) => waitFor(() => expect(screen.queryByRole('dialog', name ? { name } : undefined)).not.toBeInTheDocument());

/** The note taker's rules before anybody changed one. */
export const noteTakerRules: NoteTakerRules = {
  off: false, offPortals: [], names: {}, maxActive: 0, maxMinutes: 0, maxQueue: 0, audioRetentionHours: 0, transcriptRetentionDays: 0, segmentSeconds: 0, aloneMinutes: 0,
  cpuLimit: 95, memoryLimit: 92, diskLimit: 95, defaultLanguage: '', consentMessage: '',
};

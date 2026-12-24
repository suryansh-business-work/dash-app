/** Sessions and paths for the Admin page tests. */
import { sessionAs } from '@dashapp/platform-ui/testing';
import type { PortalDefinition } from '@dashapp/platform-ui';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, vi } from 'vitest';
import portal from '../../portal.json';

/** The portal's own definition: the choices its pages read (`useChoices`). */
export const definition = portal as unknown as PortalDefinition;

export const owner = sessionAs('admin', 'owner', 'owner@acme.com');
export const member = sessionAs('admin', 'member', 'asha@acme.com');
export const M = '/api/o/acme/m';
export const ADMIN = '/api/o/acme/admin';

/** Picks choices in the filter of a table's column. */
export async function filterBy(column: string, ...choices: string[]) {
  await userEvent.click(screen.getByRole('button', { name: new RegExp(`^Filter by ${column}( \\(filtered\\))?$`) }));
  for (const name of choices) await userEvent.click(await screen.findByRole('checkbox', { name }));
  await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
}

/** What the table on the page saves as CSV. */
export async function exported() {
  const saved: Blob[] = [];
  vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (blob: Blob) => { saved.push(blob); return 'blob:x'; }, revokeObjectURL: () => undefined }));
  await userEvent.click(screen.getByRole('button', { name: 'Export' }));
  await userEvent.click(await screen.findByRole('menuitem', { name: /^CSV: this page/ }));
  await waitFor(() => expect(saved).toHaveLength(1));
  return saved[0]!.text();
}

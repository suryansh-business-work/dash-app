/** Sample answers of the Customers server, and a visit to a page of the portal. */
export { answer, click, find, here, list, pick, rec, refused, type } from '@dashapp/platform-ui/testing';
import type { PortalDefinition } from '@dashapp/platform-ui';
import { list, opener, rec } from '@dashapp/platform-ui/testing';
import { vi } from 'vitest';
import portal from '../../../portal.json';

vi.setConfig({ testTimeout: 60_000 });

export const API = '/api/o/acme/customers';
export const M = '/api/o/acme/m';

export const ida = rec('c1', {
  name: 'Ida Moe', phone: '+91 98765 43210', city: 'Lucknow', visits: 3, spent: 2400, points: 120, rating: 4.5, marketing: false, firstSeen: '2026-11-01T10:00:00Z', lastSeen: '2026-12-20T10:00:00Z',
});

export const open = opener(portal as PortalDefinition, {
  [`GET ${M}/customers`]: list(ida, rec('c2', { name: 'Ida M', phone: '+91 91234 56780' })), [`GET ${M}/customers/c1`]: ida, [`GET ${M}/customers/c2`]: rec('c2', { name: 'Ida M' }),
});

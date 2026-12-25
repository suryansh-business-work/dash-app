/** Sample answers of the Fleet server, and a visit to a page of the portal. */
export { answer, click, here, list, pick, rec, refused, type } from '@dashapp/platform-ui/testing';
import type { PortalDefinition } from '@dashapp/platform-ui';
import { list, opener, rec } from '@dashapp/platform-ui/testing';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { JobPage, Ride, Rider } from '../api.ts';

vi.setConfig({ testTimeout: 60_000 });

export const API = '/api/o/acme/fleet';
export const M = '/api/o/acme/m';

export const job = (values: Record<string, unknown> = {}) => rec('j1', {
  number: 'J1001', status: 'new', reference: 'S-7', customerName: 'Ida Moe', stops: 2, stopsDone: 0, km: 2, price: 55, cod: 250, collected: 0, ready: true, ...values,
});
export const pickup = (values: Record<string, unknown> = {}) => rec('s1', { kind: 'pickup', name: 'Casa', address: '1 Hill Road', status: 'waiting', ...values });
export const drop = (values: Record<string, unknown> = {}) => rec('s2', { kind: 'drop', name: 'Ida Moe', address: '2 Lake Road', phone: '+919876543210', lat: 26.86, lng: 80.95, status: 'waiting', cod: 250, note: 'Blue gate', ...values });
export const page = (values: Record<string, unknown> = {}, more: Partial<JobPage> = {}): JobPage => ({ job: job(values), stops: [pickup(), { ...drop(), code: '4711' }], offers: [], ...more });

export const rider = (change: Partial<Rider> = {}): Rider => ({ id: 'r1', name: 'Ravi Kumar', phone: '+919876500001', vehicle: 'bike', duty: 'on', seenAt: '2026-12-24T10:00:00Z', lat: 26.85, lng: 80.95, cash: 90, rating: 4.5, jobs: 1, ...change });

export const ride = (change: Partial<Ride> = {}): Ride => ({ rider: { id: 'r1', name: 'Ravi Kumar', duty: 'on', vehicle: 'bike', rating: 4.5, cash: 90 }, offers: [], jobs: [], proof: 'code', today: 50, open: 120, ...change });

export const open = opener(portal as PortalDefinition, { [`GET ${M}/riders`]: list(rec('r1', { name: 'Ravi Kumar' }), rec('r2', { name: 'Asha' })) });

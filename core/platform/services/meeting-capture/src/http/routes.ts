import { WorkerError } from '../errors.js';
import type { SessionManager } from '../sessions/manager.js';
import { parseSpec, type SpecRules } from '../sessions/spec.js';
import { Reply, jsonOf, type Route } from './app.js';

const segmentIndex = (raw: string): number => {
  if (!/^\d{1,6}$/.test(raw)) throw new WorkerError('INVALID_SEGMENT', 'The part number is not a number');
  return Number(raw);
};

/**
 * The portal's half of the contract (see the README): start, look at, leave, drop a session, drop the audio of one
 * part. `GET /health` is open so the container's health check needs no secret.
 */
export function routesOf(manager: SessionManager, rules: SpecRules): Route[] {
  return [
    { method: 'GET', path: '/health', open: true, handler: () => ({ ok: true, active: manager.active, max: manager.max }) },
    {
      method: 'POST',
      path: '/sessions',
      handler: async ({ body }) => {
        const { session, created } = await manager.create(parseSpec(jsonOf(body), rules));
        return new Reply(created ? 201 : 200, await session.view());
      },
    },
    { method: 'GET', path: '/sessions/:id', handler: ({ params }) => manager.view(String(params.id)) },
    { method: 'POST', path: '/sessions/:id/leave', handler: async ({ params }) => (await manager.leave(String(params.id))).view() },
    {
      method: 'DELETE',
      path: '/sessions/:id/segments/:index',
      handler: async ({ params }) => {
        await manager.get(String(params.id)).deleteSegment(segmentIndex(String(params.index)));
        return { deleted: true };
      },
    },
    {
      method: 'DELETE',
      path: '/sessions/:id',
      handler: async ({ params }) => {
        await manager.remove(String(params.id));
        return { removed: true };
      },
    },
  ];
}

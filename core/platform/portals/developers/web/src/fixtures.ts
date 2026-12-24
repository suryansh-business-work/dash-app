/** Sample answers of the Developers server, for the tests of its pages. */
import type { PortalDefinition } from '@dashapp/platform-ui';
import { record } from '@dashapp/platform-ui/testing';
import portal from '../../portal.json';
import type { Catalogue, HealthPage } from './api.ts';
import type { ApiEndpoint, ApiParam } from './apiReference.ts';

export const definition = portal as PortalDefinition;
export const ORG = '/api/o/acme';
export const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 25 });

const param = (name: string, where: ApiParam['where'], required = true, example?: string): ApiParam => ({ name, where, required, description: `The ${name}.`, example });
const ORG_PARAM = param('org', 'path');
const MODULE = param('module', 'path', true, 'api-clients');
const call = (id: string, group: string, method: ApiEndpoint['method'], path: string, auth: ApiEndpoint['auth'], params: ApiParam[] = [], more: Partial<ApiEndpoint> = {}): ApiEndpoint =>
  ({ id, group, method, path, title: `Call ${id}`, description: `What ${id} does.`, auth, params, scope: null, sampleResponse: '{}', tryable: true, safe: false, ...more });

export const endpoints: ApiEndpoint[] = [
  call('whoami', 'Start', 'GET', '/api/v1/whoami', 'key', [], { safe: true }),
  call('modules', 'Data model', 'GET', '/api/v1/portals/{portal}/modules', 'key', [param('portal', 'path', true, 'crm')], { safe: true, scope: 'read' }),
  call('send-event', 'Events', 'POST', '/api/v1/incoming-events', 'key', [param('type', 'body', true, 'order.paid'), param('reference', 'body', false, '1042')], { scope: 'write' }),
  call('health', 'Portal', 'GET', '/health', 'none'),
  call('list', 'Records', 'GET', '/api/o/{org}/m/{module}', 'session', [ORG_PARAM, MODULE, param('q', 'query', false), param('page', 'query', false)]),
  call('create', 'Records', 'POST', '/api/o/{org}/m/{module}', 'session', [ORG_PARAM, MODULE, param('values', 'body', true, '{ "name": "Billing sync" }')]),
  call('read', 'Records', 'GET', '/api/o/{org}/m/{module}/{id}', 'session', [ORG_PARAM, MODULE, param('id', 'path')]),
  call('update', 'Records', 'PUT', '/api/o/{org}/m/{module}/{id}', 'session', [ORG_PARAM, MODULE, param('id', 'path'), param('values', 'body'), param('version', 'body', true, '1')]),
  call('delete', 'Records', 'DELETE', '/api/o/{org}/m/{module}/{id}', 'session', [ORG_PARAM, MODULE, param('id', 'path')]),
  call('mcp', 'MCP', 'POST', '/mcp', 'mcp', [], { tryable: false }),
];
export const endpoint = (id: string): ApiEndpoint => endpoints.find((e) => e.id === id)!;

const events = (portalId: string, module: string, one: string) =>
  [['created', 'created'], ['updated', 'changed']].map(([a, said]) => ({ type: `${portalId}.${module}.${a}`, label: `${one} ${said}` }));

export const catalogue: Catalogue = {
  origin: 'https://developers.example.com', base: '/api/v1', header: 'x-api-key', endpoints,
  scopes: [
    { id: 'read', label: 'Read', about: 'See the portals and their events.' },
    { id: 'write', label: 'Send events', about: 'Send events in from another app.' },
    { id: 'webhooks', label: 'Webhooks', about: 'Make and test webhooks.' },
  ],
  recordScopes: [
    { id: 'records:read', label: 'Read', about: 'List and read the records of a portal.' },
    { id: 'records:write', label: 'Read and change', about: 'Also make and change records there.' },
  ],
  errors: [{ status: 401, code: 'missing_key', about: 'No key was sent.' }, { status: 429, code: 'rate_limited', about: 'Too many calls in a minute.' }],
  events: [
    { id: 'crm', name: 'CRM', modules: [{ id: 'deals', name: 'Deals', all: 'crm.deals.*', events: events('crm', 'deals', 'Deal') }] },
    { id: 'hr', name: 'HR', modules: [{ id: 'people', name: 'People', all: 'hr.people.*', events: events('hr', 'people', 'Person') }] },
  ],
  model: [
    { id: 'crm', name: 'CRM', modules: [{ id: 'deals', name: 'Deals', titleField: 'title', fields: [{ key: 'title', label: 'Title', type: 'text' }, { key: 'stage', label: 'Stage', type: 'select', options: ['new', 'won'] }] }] },
    { id: 'hr', name: 'HR', modules: [{ id: 'people', name: 'People', titleField: 'name', fields: [{ key: 'name', label: 'Name', type: 'text' }] }] },
  ],
};

export const hook = (values: Record<string, unknown> = {}, id = 'h1') => record({
  name: 'Order sync', url: 'https://api.example.com/hooks', events: ['crm.deals.*'], status: 'active', failures: 0,
  lastSuccessAt: '2026-12-18T10:00:00Z', secretHint: '•••• x7Qa', ...values,
}, { id });

export const health: HealthPage = {
  channels: [
    { id: 'api', kind: 'channel', name: 'API with keys', state: 'ok', lastAt: '2026-12-18T10:00:00Z', error: null, calls24h: 1200, failed24h: 3 },
    { id: 'email', kind: 'channel', name: 'Email', state: 'idle', lastAt: null, error: null, calls24h: 0 },
  ],
  clients: [{ id: 'c1', kind: 'client', name: 'Billing sync', state: 'warning', lastAt: '2026-12-18T10:00:00Z', error: '429: too many calls' }],
  webhooks: [{ id: 'h1', kind: 'webhook', name: 'Order sync', state: 'failing', lastAt: '2026-12-18T10:00:00Z', error: 'It answered 500.' }],
  backlog: { pending: 2, retrying: 1, dead: 4, delivered24h: 90 },
};

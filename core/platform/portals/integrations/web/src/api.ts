import { orgApi, request, uploadFile } from '@dashapp/platform-ui';
import type { AiCatalogue, Check, Connection, ConnectionList, MapConfig, MessageCost, ParcelNews, ShippingRates, WebhookEntry, WebhookResult } from './types.ts';

export type ConnectionInput = {
  provider?: string;
  name: string;
  values: Record<string, string>;
  portals: string[];
  isDefault: boolean;
  notes?: string;
  version?: number;
  /** The emailed code, when the organization asks for one before keys change. */
  code?: string;
};

export type SendInput = {
  to?: string;
  subject?: string;
  body?: string;
  template?: string;
  /** WhatsApp: the language of the template. */
  language?: string;
  agent?: string;
  title?: string;
  mediaUrl?: string;
  link?: string;
};

export type Result = { ok: boolean; message: string; link?: string | null; answer?: string | null; reference?: string | null };

export type ImportSkipped = { name: string; provider: string | null; reason: string };
export type ImportSecrets = 'restored' | 'left-out' | 'passphrase-needed';
/** What an upload of a file would do, before anything is saved. */
export type ImportPreview = {
  planned: { name: string; provider: string; providerName: string; action: 'add' | 'replace' }[];
  skipped: ImportSkipped[];
  secrets: ImportSecrets;
};

/** What an import did. `secrets`: restored with the passphrase, left out of the file, or needing the passphrase. */
export type ImportResult = {
  created: number;
  updated: number;
  skipped: ImportSkipped[];
  secrets: ImportSecrets;
  connections: Connection[];
};

export type IntegrationRequest = { title: string; group: string; website: string; details: string };

const base = (org: string) => `${orgApi(org)}/connections`;
const one = (org: string, id: string) => `${base(org)}/${encodeURIComponent(id)}`;

export const connectionsPath = base;
export const mapsPath = (org: string) => `${orgApi(org)}/maps`;

export const createConnection = (org: string, body: ConnectionInput) => request<Connection>(base(org), { method: 'POST', body });
export const updateConnection = (org: string, id: string, body: ConnectionInput) =>
  request<Connection>(one(org, id), { method: 'PUT', body });
export const deleteConnection = (org: string, id: string) => request<unknown>(one(org, id), { method: 'DELETE' });
/** Makes it the one its slot uses (and switches it on); the slot's previous default stops being default. */
export const makeDefault = (org: string, id: string) => request<ConnectionList>(`${one(org, id)}/default`, { method: 'PUT' });
export const setActive = (org: string, id: string, active: boolean) =>
  request<ConnectionList>(`${one(org, id)}/active`, { method: 'PUT', body: { active } });
export const testConnection = (org: string, id: string) => request<Result & { connection: Connection }>(`${one(org, id)}/test`, { method: 'POST' });
export const sendTest = (org: string, id: string, body: SendInput) => request<Result>(`${one(org, id)}/send`, { method: 'POST', body });

/**
 * Where a provider posts messages and delivery reports. `signed`: whether its signature is checked (null when it has
 * none); `automatic`: the provider is told the address with each message, so nothing has to be entered there.
 */
export type InboundAddress = {
  url: string;
  verifyToken: string | null;
  signed: boolean | null;
  lastAt: string | null;
  messages: boolean;
  reports: boolean;
  /** It tells of payments, refunds and payouts instead. */
  payments?: boolean;
  /** It tells of comments, chats and mentions of a social account. */
  social?: boolean;
  automatic: boolean;
};
export const inboundAddress = (org: string, id: string, renew: boolean) => request<InboundAddress>(`${one(org, id)}/inbound`, { method: 'POST', body: { renew } });

export const attentionPath = (org: string) => `${orgApi(org)}/attention`;
export const diagnosticsPath = (org: string, id: string) => `${one(org, id)}/diagnostics`;
export const webhooksPath = (org: string, connection: string, result: WebhookResult | '') => `${orgApi(org)}/webhooks?${new URLSearchParams({ connection, result, limit: '100' })}`;
export const callsPath = (org: string, connection: string, failed: boolean) => `${orgApi(org)}/calls?${new URLSearchParams({ connection, failed: String(failed), limit: '100' })}`;
export const callRecordsPath = (org: string, id: string, page: number, number: string, from: string) => `${one(org, id)}/call-records?${new URLSearchParams({ page: String(page), number, from })}`;
export const callRecordPath = (org: string, id: string, call: string) => `${one(org, id)}/call-records/${encodeURIComponent(call)}`;

/** Reads a kept post of the provider again, as if it had just arrived. */
export const replayWebhook = (org: string, id: string) => request<WebhookEntry>(`${orgApi(org)}/webhooks/${encodeURIComponent(id)}/replay`, { method: 'POST' });
export const readBalance = (org: string, id: string) => request<{ balance: { amount: number; currency: string }; low: boolean }>(`${one(org, id)}/balance`);
/** Reads the approved templates from the provider now; `busy`: it is already being done. */
export const syncTemplates = (org: string, id: string) => request<{ count: number | null; busy: boolean }>(`${one(org, id)}/templates/sync`, { method: 'POST' });
/** Reads the inbox now. `started`: it was the first time, which only says from when on mails are told. */
export const readMail = (org: string, id: string) => request<{ told: number | null; busy: boolean; started: boolean }>(`${one(org, id)}/mail`, { method: 'POST' });
/** Ends a Gmail permission at Google and deletes the tokens. `removed`: a mailbox added from Communications is gone; `note`: what Google did not confirm. */
export const revokeWarmup = (org: string, id: string) => request<{ removed: boolean; note: string }>(`${one(org, id)}/warmup/revoke`, { method: 'POST', body: {} });
/** Reads a social account now. */
export const readSocial = (org: string, id: string) => request<{ told: number | null; busy: boolean }>(`${one(org, id)}/social`, { method: 'POST' });
/** Asks Meta to post what happens on the account to the app's address. */
export const subscribeSocial = (org: string, id: string) => request<{ fields: string[] }>(`${one(org, id)}/social/subscribe`, { method: 'POST' });
/** Asks the provider about what is still "sent"; `news`: how many it had an answer for. */
export const askStatus = (org: string, id: string) => request<{ asked: number; news: number }>(`${one(org, id)}/reconcile`, { method: 'POST' });

export const slackPath = (org: string, id: string) => `${one(org, id)}/slack`;
export const joinChannel = (org: string, id: string, channel: string) => request<unknown>(`${slackPath(org, id)}/join`, { method: 'POST', body: { channel } });
export const setDefaultChannel = (org: string, id: string, channel: string) => request<Connection>(`${slackPath(org, id)}/channel`, { method: 'PUT', body: { channel } });
export const modelsPath = (org: string, id: string) => `${one(org, id)}/models`;
export const setModel = (org: string, id: string, model: string) => request<Connection>(`${one(org, id)}/model`, { method: 'PUT', body: { model } });
export const shippingRates = (org: string, id: string, body: { toPostcode: string; weightKg: string; cod: string }) => request<ShippingRates>(`${one(org, id)}/rates`, { method: 'POST', body });
export const parcelAction = (org: string, id: string, action: 'track' | 'label' | 'cancel') => request<ParcelNews>(`${orgApi(org)}/shipments/${encodeURIComponent(id)}/${action}`, { method: 'POST', body: {} });
export const aiModelsPath = (org: string) => `${orgApi(org)}/ai-models`;
export const syncAiModels = (org: string) => request<{ results: { name: string; count?: number | null; busy?: boolean; error?: string }[] }>(`${aiModelsPath(org)}/sync`, { method: 'POST', body: {} });
/** The organization's own price and end of a model; what is left out is what was read. */
export const setAiPrice = (org: string, id: string, body: { input: number | null; output: number | null; ends: string }) => request<AiCatalogue>(`${aiModelsPath(org)}/${encodeURIComponent(id)}/price`, { method: 'PUT', body });
export const setAiLimits = (org: string, body: AiCatalogue['limits']) => request<AiCatalogue>(`${orgApi(org)}/ai-model-limits`, { method: 'PUT', body });
export const setAiDefault = (org: string, body: { task: string; connection: string; model: string; features?: string[] }) => request<AiCatalogue>(`${orgApi(org)}/ai-defaults`, { method: 'PUT', body });
export const numberPath = (org: string, id: string) => `${one(org, id)}/number`;
export const costPath = (org: string, category: string, to: string, count: number) => `${orgApi(org)}/whatsapp-cost?${new URLSearchParams({ category, to, count: String(count) })}`;

export type Preflight = { ok: boolean; checks: Check[]; cost: MessageCost | null };
/** Would this WhatsApp message be taken, and what would it cost? Nothing is sent. */
export const preflight = (org: string, id: string, body: SendInput) => request<Preflight>(`${one(org, id)}/preflight`, { method: 'POST', body });

export const portalsPath = (org: string) => `${orgApi(org)}/portals`;
/** Lets a portal send through a connection; an empty one is the slot's default. */
export const assignPortal = (org: string, body: { portal: string; slot: string; connection: string }) => request<unknown>(portalsPath(org), { method: 'PUT', body });

export type CodeChannel = '' | 'sms' | 'voice' | 'email' | 'whatsapp';
/** The steps after a sign-in code was sent: send it again, or check what the person typed. */
export const codeStep = (org: string, id: string, body: { step: 'resend' | 'check'; reference: string; code: string; channel: CodeChannel }) =>
  request<Result>(`${one(org, id)}/code`, { method: 'POST', body });

/** The download file: the named connections (all when empty), with their secrets sealed by the passphrase if given. */
export const exportConnections = (org: string, ids: string[], passphrase: string, code = '') =>
  request<unknown>(`${base(org)}/export`, { method: 'POST', body: { ids, passphrase, code } });
export const importConnections = (org: string, file: unknown, passphrase: string, code = '') =>
  request<ImportResult>(`${base(org)}/import`, { method: 'POST', body: { file, passphrase, code } });
export const previewImport = (org: string, file: unknown) =>
  request<ImportPreview>(`${base(org)}/import`, { method: 'POST', body: { file, preview: true } });

/** Sends a file to a storage connection: up to this portal first (checked, 25 MB at most), then on to the provider. */
export async function uploadTo(org: string, id: string, file: File, folder: string, onProgress?: (fraction: number) => void) {
  const stored = await uploadFile(org, file, null, onProgress);
  return request<Result & { url?: string | null; path?: string }>(`${one(org, id)}/upload`, { method: 'POST', body: { fileId: stored.id, folder } });
}

/** The groups' managers, and whether keys ask for an emailed code. */
export const accessPath = (org: string) => `${orgApi(org)}/managers`;
export const setManagers = (org: string, group: string, emails: string[]) => request<{ group: string; emails: string[] }>(`${accessPath(org)}/delegates/${encodeURIComponent(group)}`, { method: 'PUT', body: { emails } });
export const setStepUp = (org: string, on: boolean, code: string) => request<{ stepUp: boolean }>(`${accessPath(org)}/step-up`, { method: 'PUT', body: { on, code } });
/** Emails a code to the signed-in person; `sentTo` is the address with its name hidden. */
export const askCode = (org: string) => request<{ sentTo: string; minutes: number }>(`${accessPath(org)}/code`, { method: 'POST', body: {} });

/** One piece of work through a connection (DNS records, Vobiz applications and numbers ...), as `ops.rs` knows it. */
export const runWork = async <T>(org: string, id: string, kind: string, args: Record<string, unknown> = {}) =>
  (await request<{ ok: true; data: T }>(`${one(org, id)}/run`, { method: 'POST', body: { kind, args } })).data;

export const agentsPath = (org: string) => `${orgApi(org)}/calling/agents`;
export const setAgent = (org: string, email: string, body: { enabled: boolean; callerId: string }) => request<unknown>(`${agentsPath(org)}/${encodeURIComponent(email)}`, { method: 'PUT', body });

export const requestIntegration = (org: string, body: IntegrationRequest) => request<unknown>(`${orgApi(org)}/requests`, { method: 'POST', body });

/** Starts the provider's consent screen; the browser comes back to this page. */
export async function authorize(org: string, id: string): Promise<void> {
  const { url } = await request<{ url: string }>(`${one(org, id)}/authorize`, { method: 'POST' });
  window.location.assign(url);
}

/** Saves `data` as a JSON file in the browser's downloads. */
export function downloadJson(name: string, data: unknown) {
  const url = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}

export type { MapConfig };

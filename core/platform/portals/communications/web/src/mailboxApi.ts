/** The inboxes that are read for new emails (server/src/mailboxes.rs). */
import { orgApi, request } from '@dashapp/platform-ui';
import { useEffect, useState } from 'react';
import { useSearchParams } from 'react-router-dom';

/** What Support does with the mails of an address. */
export type Rule = { address: string; displayName: string; opens: 'support' | 'problem'; promise: string; ai: boolean; answers: boolean; takes: boolean };
export type Mailbox = {
  id: string;
  name: string;
  provider: string;
  kind: 'gmail' | 'microsoft365' | 'smtp';
  address: string;
  state: 'connected' | 'disconnected' | 'error' | 'off';
  problem: string;
  /** Its inbox is read, not only used to send. */
  reads: boolean;
  reading: boolean;
  lastReadAt: string | null;
  lastError: string;
  connectedAt: string | null;
  /** Added here, and gone when disconnected. */
  added: boolean;
  rule: Rule | null;
};
export type Mailboxes = { items: Mailbox[]; waiting: Rule[]; support: string; integrations: string };

export const mailboxesPath = (org: string) => `${orgApi(org)}/mailboxes`;
const act = <T>(org: string, id: string, action: string) => request<T>(`${mailboxesPath(org)}/${encodeURIComponent(id)}/${action}`, { method: 'POST', body: {} });
type Going = { id: string; url: string };
export const connectMailbox = (org: string, id: string) => act<Going>(org, id, 'connect');
export const addMailbox = (org: string, body: { like: string; name: string }) => request<Going>(mailboxesPath(org), { method: 'POST', body });
export const readMailbox = (org: string, id: string) => act<{ told: number | null; busy: boolean; started: boolean }>(org, id, 'read');
export const stopMailbox = (org: string, id: string) => act<{ stopped: boolean }>(org, id, 'stop');
export const disconnectMailbox = (org: string, id: string) => act<{ removed: boolean; note: string }>(org, id, 'disconnect');

/** A mailbox of the person who looks (server/src/own_mailboxes.rs). */
export type OwnMailbox = Pick<Mailbox, 'id' | 'provider' | 'address' | 'state' | 'problem' | 'connectedAt'> & { usual: boolean };
export type OwnMailboxes = { items: OwnMailbox[]; apps: Array<{ id: string; name: string }>; integrations: string };
export const ownMailboxesPath = (org: string) => `${orgApi(org)}/my-mailboxes`;
export const addMine = (org: string, like: string) => request<Going>(ownMailboxesPath(org), { method: 'POST', body: { like } });
export const actOnMine = (org: string, id: string, action: 'connect' | 'usual' | 'test' | 'disconnect') =>
  request<{ url: string; to: string; note: string }>(`${ownMailboxesPath(org)}/${encodeURIComponent(id)}/${action}`, { method: 'POST', body: {} });

/** What the sign-in page sent the browser back with. It stays until it is closed, as it is said nowhere else. */
export function useOutcome() {
  const [params, setParams] = useSearchParams();
  const [outcome, setOutcome] = useState<{ error: string } | { connected: string } | null>(null);
  useEffect(() => {
    const error = params.get('error');
    const connected = params.get('connected');
    if (!error && !connected) return;
    setOutcome(error ? { error } : { connected: connected! });
    setParams((now) => { now.delete('error'); now.delete('connected'); return now; }, { replace: true });
  }, [params, setParams]);
  return [outcome, () => setOutcome(null)] as const;
}

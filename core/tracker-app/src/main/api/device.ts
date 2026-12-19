import type {
  Claim, ConsentReply, ConsentText, DayDetail, Days, DeviceFacts, Earnings, Heartbeat, HeartbeatAnswer, Interval, ItemResult, Message, Messages, NewClaim, Pairing, Place, Presence, Projects,
  Session, ShotAnswer, ShotFacts, SyncAnswer, TokenAnswer, UpdateAnswer,
} from '../../shared/api.ts';
import type { Http } from './http.ts';

/** Every call of the device API (DEVICE_API.md), by name. */
export const deviceApi = (http: Http) => ({
  pair: (codeChallenge: string, login: string, device: DeviceFacts) =>
    http.post<Pairing>('pair', { codeChallenge, codeChallengeMethod: 'S256', ...(login && { login }), device }),
  token: (pairId: string, codeVerifier: string) => http.post<TokenAnswer>('token', { pairId, codeVerifier }),
  heartbeat: (body: Heartbeat) => http.post<HeartbeatAnswer>('heartbeat', body),
  consent: () => http.get<ConsentText>('consent'),
  answerConsent: (version: string, answer: ConsentReply, name: string) => http.post<{ accepted: boolean; acceptedAt: number | null }>('consent', { version, answer, ...(name && { name }) }),
  sync: (clientNow: number, sessions: Session[], intervals: Interval[]) => http.post<SyncAnswer>('sync', { clientNow, sessions, intervals }),
  shot: (clientNow: number, facts: ShotFacts) => http.post<ShotAnswer>('screenshots', { clientNow, ...facts }),
  shotPart: (id: string, part: number, bytes: Uint8Array) => http.postBytes<ShotAnswer>(`screenshots/${id}/parts/${part}`, bytes),
  deleteShot: (id: string) => http.post(`screenshots/${id}/delete`),
  projects: () => http.get<Projects>('projects'),
  days: (from: string, to: string) => http.get<Days>(`days?from=${from}&to=${to}`),
  day: (day: string) => http.get<DayDetail>(`day?day=${day}`),
  earnings: () => http.get<Earnings>('earnings'),
  timeZone: (timeZone: string) => http.post<{ timeZone: string }>('time-zone', { timeZone }),
  claims: () => http.get<{ claims: Claim[] }>('claims'),
  addClaim: (claim: NewClaim) => http.post<{ claim: Claim }>('claims', claim),
  withdrawClaim: (id: string) => http.post(`claims/${id}/withdraw`),
  presence: (state: Presence['state'], note: string) => http.post<{ presence: Presence }>('presence', { state, note }),
  places: (clientNow: number, items: Place[]) => http.post<{ items: ItemResult[] }>('locations', { clientNow, items }),
  messages: () => http.get<Messages>('messages'),
  sendMessage: (id: string, text: string) => http.post<{ message: Message }>('messages', { id, text }),
  readMessages: (upTo: number) => http.post<{ unread: number }>('messages/read', { upTo }),
  noticeSeen: (id: string) => http.post(`notices/${encodeURIComponent(id)}/seen`),
  update: (platform: string, arch: string, version: string) => http.get<UpdateAnswer>(`update?${new URLSearchParams({ platform, arch, version }).toString()}`),
  signOut: () => http.post('sign-out'),
});

export type DeviceApi = ReturnType<typeof deviceApi>;

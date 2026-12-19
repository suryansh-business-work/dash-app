/** Emails made of blocks, how they look, and the organization's own contact fields, as the server keeps them. */
import { orgApi, request } from '@dashapp/platform-ui';

export type Block = { kind: string; title: string; text: string; label: string; link: string; picture: string; alt: string; align: string; size: string };
export type Design = { noLogo: boolean; blocks: Block[] };
export type Theme = {
  logo: string; logoAlt: string; logoWidth: number; logoAlign: string; background: string; paper: string; ink: string; accent: string; font: string; round: number; footer: string;
};
/** The email as it will be; `problem` is what is still missing. */
export type Page = { html: string; size: number; most: number; problem: string | null };
export type OwnField = { key: string; label: string };
export type OwnFields = { items: OwnField[] };

export const KINDS: Record<string, string> = { title: 'Title', text: 'Text', button: 'Button', picture: 'Picture', beside: 'Picture with text', line: 'Line', space: 'Space' };
export const FONTS: Record<string, string> = { arial: 'Arial', verdana: 'Verdana', trebuchet: 'Trebuchet', georgia: 'Georgia', courier: 'Courier' };

export const themePath = (org: string) => `${orgApi(org)}/email-theme`;
export const saveTheme = (org: string, body: Theme) => request<{ theme: Theme; changed: number }>(themePath(org), { method: 'PUT', body });
export const previewEmail = (org: string, body: { design: Design; theme?: Theme }) => request<Page>(`${orgApi(org)}/email-design/preview`, { method: 'POST', body });
export const ownFieldsPath = (org: string) => `${orgApi(org)}/contact-fields`;
export const saveOwnFields = (org: string, body: OwnFields) => request<OwnFields>(ownFieldsPath(org), { method: 'PUT', body });

export const newBlock = (kind: string, more: Partial<Block> = {}): Block => ({ kind, title: '', text: '', label: '', link: '', picture: '', alt: '', align: 'left', size: 'medium', ...more });
/** Emails to start from. */
export const STARTS: Record<string, Block[]> = {
  News: [
    newBlock('title', { title: 'What is new' }), newBlock('text', { text: 'Hi {{first_name|there}},\n\nthis is what happened lately.' }),
    newBlock('beside'), newBlock('line'), newBlock('text', { text: 'See you soon\n{{organization}}' }),
  ],
  Offer: [
    newBlock('picture', { size: 'large', align: 'center' }), newBlock('title', { title: 'Only this week', size: 'large', align: 'center' }),
    newBlock('text', { text: 'Hi {{first_name|there}}, here is something for you.', align: 'center' }), newBlock('button', { label: 'See the offer', align: 'center' }),
  ],
  Invitation: [
    newBlock('title', { title: 'You are invited' }), newBlock('text', { text: 'Hi {{first_name|there}},\n\nWhen:\nWhere:' }), newBlock('button', { label: 'I will come' }),
  ],
};

/** A campaign's kept blocks; none when there are none yet. */
export function readDesign(kept: string): Design {
  const { noLogo = false, blocks = [] } = (kept ? JSON.parse(kept) : {}) as Partial<Design>;
  return { noLogo, blocks: blocks.map((b) => newBlock('text', b)) };
}

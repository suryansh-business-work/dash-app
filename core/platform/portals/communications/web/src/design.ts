/** An email made of blocks, as a template's `design` keeps it (the server writes the HTML from it). */
export type Align = 'left' | 'center' | 'right';
export type Block =
  | { type: 'heading' | 'text'; text: string; align: Align }
  | { type: 'button'; label: string; url: string; align: Align }
  | { type: 'image'; url: string; alt: string; link: string; width: number | null; align: Align }
  | { type: 'divider' }
  | { type: 'spacer'; height: number | null }
  | { type: 'columns'; columns: Column[] };
export type Column = { blocks: Block[] };
export type Kind = Block['type'];
export type Design = { color: string; background: string; blocks: Block[] };

export const KINDS: Record<Kind, string> = { heading: 'Heading', text: 'Text', button: 'Button', image: 'Picture', divider: 'Line', spacer: 'Space', columns: 'Columns' };

/** What a new block looks like. */
export function newBlock(type: Kind): Block {
  switch (type) {
    case 'heading': return { type, text: 'Heading', align: 'left' };
    case 'text': return { type, text: 'Write something here.', align: 'left' };
    case 'button': return { type, label: 'Open', url: 'https://', align: 'left' };
    case 'image': return { type, url: 'https://', alt: '', link: '', width: null, align: 'left' };
    case 'divider': return { type };
    case 'spacer': return { type, height: 24 };
    case 'columns': return { type, columns: [{ blocks: [newBlock('text')] }, { blocks: [newBlock('text')] }] };
  }
}

/** What an email starts with when someone goes from HTML to blocks. */
export const firstDesign = (subject: string): Design => ({
  color: '#1f2933', background: '', blocks: [{ type: 'heading', text: subject || 'Heading', align: 'left' }, { type: 'text', text: 'Hello {{name}},', align: 'left' }],
});

/** What an email starts with when someone goes on in MJML. */
export const firstMjml = (subject: string): string => `<mjml>
  <mj-body>
    <mj-section>
      <mj-column>
        <mj-text font-size="24px" font-weight="700">${subject.replace(/&/g, '&amp;').replace(/</g, '&lt;') || 'Heading'}</mj-text>
        <mj-text>Hello {{name}},</mj-text>
      </mj-column>
    </mj-section>
  </mj-body>
</mjml>
`;

/** A kept design, or null when there is none (or it cannot be read). */
export function designOf(raw: string): Design | null {
  try {
    const v = JSON.parse(raw) as Partial<Design> | null;
    return Array.isArray(v?.blocks) ? { color: v.color ?? '#1f2933', background: v.background ?? '', blocks: v.blocks } : null;
  } catch {
    return null;
  }
}

/** `n` columns: new ones are empty, and what stood in one that goes joins the last. */
export function columnsOf(now: Column[], n: number): Column[] {
  const kept = now.slice(0, n);
  while (kept.length < n) kept.push({ blocks: [] });
  const rest = now.slice(n).flatMap((c) => c.blocks);
  return kept.map((c, i) => (i === n - 1 ? { blocks: [...c.blocks, ...rest] } : c));
}

/** The list with the item at `from` standing at `to`. */
export function moved<T>(list: readonly T[], from: number, to: number): T[] {
  const next = [...list];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}

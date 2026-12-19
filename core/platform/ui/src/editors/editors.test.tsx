import { EditorView } from '@codemirror/view';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { Editor } from '@tiptap/react';
import { useState, type ReactElement } from 'react';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { ColorModeProvider } from '../colorMode.tsx';
import { CodeEditor, formatJson, formatMarkup, type CodeEditorProps } from './CodeEditor.tsx';
import { languageOf } from './CodeEditorImpl.tsx';
import { HtmlPreview, PREVIEW_WIDTHS, previewDocument } from './HtmlPreview.tsx';
import { RichTextEditor, RichTextView, mentionsOf, plainTextOf, sanitizeHtml, type MentionItem, type RichTextEditorProps } from './RichTextEditor.tsx';
import { caretAnchor, safeLink } from './RichTextEditorImpl.tsx';

// jsdom has no layout: ProseMirror and CodeMirror measure text ranges, so give them empty boxes.
beforeAll(() => {
  const box = { x: 0, y: 0, width: 0, height: 0, top: 0, right: 0, bottom: 0, left: 0, toJSON: () => ({}) } as DOMRect;
  Range.prototype.getClientRects = () => Object.assign([], { item: () => null }) as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect = () => box;
  document.elementFromPoint = () => null;
  // tiptap's mention command collapses the window selection, which jsdom refuses when it has no range.
  const collapse = Selection.prototype.collapseToEnd;
  Selection.prototype.collapseToEnd = function collapseToEnd(this: Selection) { if (this.rangeCount) collapse.call(this); };
});

const themed = (ui: ReactElement) => render(<ColorModeProvider initial="light">{ui}</ColorModeProvider>);

describe('rich text helpers', () => {
  it('finds mentions, plain text and safe HTML', () => {
    const html = '<p>Hi <span data-type="mention" data-id="a@x" data-label="Asha">@Asha</span> and <span data-type="mention" data-id="r@x">@Ravi</span> <span data-type="mention" data-id="a@x">@Asha</span><span data-type="mention" data-id="">@nobody</span></p>';
    expect(mentionsOf(html)).toEqual([{ id: 'a@x', label: 'Asha' }, { id: 'r@x', label: 'Ravi' }]);
    expect(plainTextOf('<p>One   two</p><ul><li>a</li><li>b</li></ul><p></p><p></p><p>end<br>line</p>')).toBe('One two\na\nb\n\nend\nline');
    const clean = sanitizeHtml('<p onclick="x()">Hi<script>alert(1)</script><a href="javascript:alert(1)">bad</a><a href="https://x.com" target="_blank">ok</a><iframe src="x"></iframe><span data-type="mention" data-id="a">@a</span></p>');
    expect(clean).not.toMatch(/script|onclick|javascript|iframe/);
    expect(clean).toContain('target="_blank"');
    expect(clean).toContain('data-id="a"');
  });

  it('shows saved rich text, or a dash when empty', () => {
    const view = themed(<><RichTextView html="<p>Saved <b>note</b></p>" /><RichTextView html={null} /><RichTextView html="<script>x</script>" emptyText="Nothing yet" /></>);
    expect(screen.getByText('note').tagName).toBe('B');
    expect(screen.getByText('—')).toBeInTheDocument();
    expect(screen.getByText('Nothing yet')).toBeInTheDocument();
    view.unmount();
  });

  it('accepts web, mail and phone links only', () => {
    expect(safeLink('  ')).toBeNull();
    expect(safeLink('mailto:a@x.com')).toBe('mailto:a@x.com');
    expect(safeLink('TEL:+911234')).toBe('TEL:+911234');
    expect(safeLink('example.com/a')).toBe('https://example.com/a');
    expect(safeLink('http://example.com')).toBe('http://example.com/');
    expect(safeLink('javascript:alert(1)')).toBeNull();
    expect(safeLink('https://exa mple.com')).toBeNull();
  });

  it('anchors the mention list at the caret, or at a zero box', () => {
    const rect = { top: 5 } as DOMRect;
    expect(caretAnchor(() => rect).getBoundingClientRect()).toBe(rect);
    expect(caretAnchor(() => null).getBoundingClientRect()).toMatchObject({ width: 0, height: 0 });
    expect(caretAnchor(null).getBoundingClientRect()).toMatchObject({ top: 0 });
  });
});

type RichProps = Partial<RichTextEditorProps> & { initial?: string };
function Rich({ initial = '', onChange, ...props }: Readonly<RichProps>) {
  const [value, setValue] = useState(initial);
  return (
    <ColorModeProvider initial="light">
      <RichTextEditor label="Notes" {...props} value={value} onChange={(html) => { onChange?.(html); setValue(html); }} />
      <button type="button" onClick={() => setValue('<p>Reset text</p>')}>Reset</button>
      <output aria-label="html">{value}</output>
    </ColorModeProvider>
  );
}

const editorOf = (name = 'Notes') => (screen.getByRole('textbox', { name }) as HTMLElement & { editor: Editor }).editor;
const html = () => screen.getByLabelText('html').textContent;

describe('RichTextEditor', () => {
  it('edits and formats text from the toolbar, counts characters and takes a value from outside', async () => {
    const onChange = vi.fn();
    render(<Rich onChange={onChange} maxLength={50} placeholder="Write a note" helperText="Shown on the lead" minHeight={80} />);
    const box = await screen.findByRole('textbox', { name: 'Notes' });
    expect(box).toHaveAttribute('aria-invalid', 'false');
    expect(screen.getByText('Shown on the lead')).toBeInTheDocument();
    const editor = editorOf();
    act(() => { editor.commands.insertContent('Hello'); });
    expect(html()).toBe('<p>Hello</p>');
    expect(screen.getByText('5 / 50')).toBeInTheDocument();

    act(() => { editor.commands.selectAll(); });
    await userEvent.click(screen.getByRole('button', { name: 'Bold' }));
    expect(html()).toContain('<strong>Hello</strong>');
    expect(screen.getByRole('button', { name: 'Bold' })).toHaveAttribute('aria-pressed', 'true');
    for (const name of ['Italic', 'Underline', 'Strikethrough']) {
      act(() => { editor.commands.selectAll(); });
      await userEvent.click(screen.getByRole('button', { name }));
    }
    expect(html()).toMatch(/<em>|<u>|<s>/);
    await userEvent.click(screen.getByRole('button', { name: 'Bulleted list' }));
    expect(html()).toContain('<ul>');
    await userEvent.click(screen.getByRole('button', { name: 'Numbered list' }));
    expect(html()).toContain('<ol>');
    await userEvent.click(screen.getByRole('button', { name: 'Quote' }));
    expect(html()).toContain('<blockquote>');
    await userEvent.click(screen.getByRole('button', { name: 'Undo' }));
    expect(html()).not.toContain('<blockquote>');
    await userEvent.click(screen.getByRole('button', { name: 'Redo' }));
    expect(html()).toContain('<blockquote>');

    act(() => { editor.commands.clearContent(true); });
    expect(html()).toBe('');
    const calls = onChange.mock.calls.length;
    await userEvent.click(screen.getByRole('button', { name: 'Reset' }));
    expect(box).toHaveTextContent('Reset text');
    expect(onChange.mock.calls.length).toBe(calls);
  });

  it('adds, rejects and removes links', async () => {
    render(<Rich initial="<p>Visit us</p>" />);
    await screen.findByRole('textbox', { name: 'Notes' });
    const editor = editorOf();
    act(() => { editor.commands.selectAll(); });
    await userEvent.click(screen.getByRole('button', { name: 'Link' }));
    const field = await screen.findByRole('textbox', { name: 'Link address' });
    expect(field).toHaveValue('');
    expect(screen.queryByRole('button', { name: 'Remove link' })).not.toBeInTheDocument();
    await userEvent.type(field, 'javascript:alert(1)');
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(screen.getByText('Enter a web address, like example.com')).toBeInTheDocument();
    await userEvent.clear(field);
    expect(screen.queryByText('Enter a web address, like example.com')).not.toBeInTheDocument();
    await userEvent.type(field, 'example.com{Enter}');
    await waitFor(() => expect(screen.queryByRole('textbox', { name: 'Link address' })).not.toBeInTheDocument());
    expect(html()).toContain('href="https://example.com/"');

    act(() => { editor.commands.selectAll(); });
    await userEvent.click(screen.getByRole('button', { name: 'Link' }));
    expect(await screen.findByRole('textbox', { name: 'Link address' })).toHaveValue('https://example.com/');
    await userEvent.click(screen.getByRole('button', { name: 'Remove link' }));
    await waitFor(() => expect(html()).not.toContain('href'));

    await userEvent.click(screen.getByRole('button', { name: 'Link' }));
    await screen.findByRole('textbox', { name: 'Link address' });
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('textbox', { name: 'Link address' })).not.toBeInTheDocument());
  });

  it('moves between toolbar buttons with the arrow keys', async () => {
    render(<Rich />);
    await screen.findByRole('textbox', { name: 'Notes' });
    const toolbar = screen.getByRole('toolbar', { name: 'Notes formatting' });
    screen.getByRole('button', { name: 'Bold' }).focus();
    fireEvent.keyDown(toolbar, { key: 'ArrowRight' });
    expect(screen.getByRole('button', { name: 'Italic' })).toHaveFocus();
    fireEvent.keyDown(toolbar, { key: 'ArrowLeft' });
    fireEvent.keyDown(toolbar, { key: 'ArrowLeft' });
    expect(screen.getByRole('button', { name: 'Link' })).toHaveFocus();
    fireEvent.keyDown(toolbar, { key: 'a' });
    expect(screen.getByRole('button', { name: 'Link' })).toHaveFocus();
  });

  it('can be disabled, show an error, hide the toolbar and take focus', async () => {
    const view = render(<Rich disabled error initial="<p>Locked</p>" />);
    const box = await screen.findByRole('textbox', { name: 'Notes' });
    expect(box).toHaveAttribute('contenteditable', 'false');
    expect(box).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('button', { name: 'Bold' })).toBeDisabled();
    fireEvent.keyDown(screen.getByRole('toolbar'), { key: 'ArrowRight' });
    view.unmount();
    render(<Rich hideToolbar autoFocus />);
    await screen.findByRole('textbox', { name: 'Notes' });
    expect(screen.queryByRole('toolbar')).not.toBeInTheDocument();
  });
});

const people: MentionItem[] = Array.from({ length: 10 }, (_, i) => ({ id: `p${i}@x`, label: `Person ${i}`, hint: i === 0 ? 'Sales' : undefined }));

describe('RichTextEditor mentions', () => {
  const keyOn = (key: string) => fireEvent.keyDown(screen.getByRole('textbox', { name: 'Notes' }), { key });

  it('suggests people after @, moves through them with the arrow keys and inserts the chosen one', async () => {
    const mentions = vi.fn(async (query: string) => (query === 'zz' ? [] : people));
    render(<Rich mentions={mentions} />);
    await screen.findByRole('textbox', { name: 'Notes' });
    const editor = editorOf();
    act(() => { editor.commands.insertContent('Hi @Pe'); });
    const list = screen.getByRole('listbox', { name: 'Mention suggestions' });
    await waitFor(() => expect(within(list).getAllByRole('option')).toHaveLength(8));
    expect(mentions).toHaveBeenCalledWith('Pe', expect.any(AbortSignal));
    expect(within(list).getAllByRole('option')[0]).toHaveAttribute('aria-selected', 'true');
    expect(within(list).getByText('Sales')).toBeInTheDocument();
    keyOn('ArrowDown');
    expect(within(list).getAllByRole('option')[1]).toHaveAttribute('aria-selected', 'true');
    keyOn('ArrowUp');
    keyOn('ArrowUp');
    expect(within(list).getAllByRole('option')[7]).toHaveAttribute('aria-selected', 'true');
    keyOn('x');
    keyOn('Enter');
    await waitFor(() => expect(screen.queryAllByRole('option')).toHaveLength(0));
    expect(mentionsOf(html()!)).toEqual([{ id: 'p7@x', label: 'Person 7' }]);

    act(() => { editor.commands.insertContent(' @zz'); });
    expect(await screen.findByText('No matches')).toBeInTheDocument();
    keyOn('ArrowDown');
    keyOn('Escape');
    await waitFor(() => expect(screen.queryByText('No matches')).not.toBeInTheDocument());
  });

  it('picks with Tab or a click, waits for a slow search and survives a failed one', async () => {
    let release: (items: MentionItem[]) => void = () => {};
    const mentions = vi.fn((query: string) => {
      if (query === 'slow') return new Promise<MentionItem[]>((resolve) => { release = resolve; });
      if (query === 'bad') return Promise.reject(new Error('down'));
      return Promise.resolve(people.slice(0, 2));
    });
    render(<Rich mentions={mentions} />);
    await screen.findByRole('textbox', { name: 'Notes' });
    const editor = editorOf();
    act(() => { editor.commands.insertContent('@P'); });
    await screen.findAllByRole('option');
    keyOn('Tab');
    await waitFor(() => expect(mentionsOf(html()!)).toHaveLength(1));

    act(() => { editor.commands.insertContent(' @Pe'); });
    const options = await screen.findAllByRole('option');
    fireEvent.mouseDown(options[1]!);
    await waitFor(() => expect(mentionsOf(html()!).map((m) => m.id)).toEqual(['p0@x', 'p1@x']));

    act(() => { editor.commands.insertContent(' @slow'); });
    expect(await screen.findByText('Searching…')).toBeInTheDocument();
    await act(async () => release(people.slice(3, 4)));
    expect(await screen.findByRole('option', { name: 'Person 3' })).toBeInTheDocument();
    keyOn('Escape');

    act(() => { editor.commands.insertContent(' @bad'); });
    expect(await screen.findByText('No matches')).toBeInTheDocument();
  });
});

function Code(props: Readonly<Partial<CodeEditorProps> & { start?: string }>) {
  const [value, setValue] = useState(props.start ?? '<div><p>Hi</p></div>');
  const [language, setLanguage] = useState(props.language ?? 'html');
  const [readOnly, setReadOnly] = useState(false);
  return (
    <ColorModeProvider initial="light">
      <CodeEditor label="Template" {...props} language={language} readOnly={readOnly} value={value} onChange={props.onChange === undefined ? setValue : props.onChange} />
      <button type="button" onClick={() => setValue('{"a":1}')}>Load JSON</button>
      <button type="button" onClick={() => setLanguage('json')}>As JSON</button>
      <button type="button" onClick={() => setReadOnly((r) => !r)}>Toggle read only</button>
      <output aria-label="code">{value}</output>
    </ColorModeProvider>
  );
}

const codeView = (host: HTMLElement) => EditorView.findFromDOM(host.querySelector('.cm-editor') as HTMLElement)!;

describe('code helpers', () => {
  it('formats JSON and leaves broken JSON alone', () => {
    expect(formatJson('{"a":[1,2]}')).toBe('{\n  "a": [\n    1,\n    2\n  ]\n}');
    expect(formatJson('{oops')).toBe('{oops');
  });

  it('formats HTML and MJML one element per line, keeping raw text', () => {
    expect(formatMarkup('')).toBe('');
    expect(formatMarkup('<!DOCTYPE html><html><head><meta charset="utf-8"><style>p { color: red }</style></head><body><!-- note --><p>Hello   <b>you</b></p><br/><img src="x">  </body></html></div>'))
      .toBe([
        '<!DOCTYPE html>',
        '<html>',
        '  <head>',
        '    <meta charset="utf-8">',
        '    <style>p { color: red }</style>',
        '  </head>',
        '  <body>',
        '    <!-- note -->',
        '    <p>',
        '      Hello',
        '      <b>',
        '        you',
        '      </b>',
        '    </p>',
        '    <br/>',
        '    <img src="x">',
        '  </body>',
        '</html>',
        '</div>',
      ].join('\n'));
    expect(formatMarkup('<mj-text>Hi <b>there</b></mj-text ><mj-text>open')).toBe('<mj-text>Hi <b>there</b></mj-text >\n<mj-text>open');
  });

  it('picks a language', () => {
    expect(languageOf('text')).toEqual([]);
    for (const lang of ['html', 'mjml', 'json'] as const) expect(languageOf(lang)).toBeTruthy();
  });
});

describe('CodeEditor', () => {
  it('edits, formats, wraps and follows value, language and read-only changes', async () => {
    const view = render(<Code height={200} placeholder="Paste HTML" helperText="Inline styles only" error />);
    const content = await screen.findByRole('textbox', { name: 'Template' });
    expect(screen.getByText('Inline styles only')).toBeInTheDocument();
    const host = view.container.querySelector('[data-language]') as HTMLElement;
    const cm = codeView(host);
    act(() => { cm.dispatch({ changes: { from: 0, insert: '<!-- top -->' } }); });
    expect(screen.getByLabelText('code')).toHaveTextContent('<!-- top --><div><p>Hi</p></div>');

    await userEvent.click(screen.getByRole('button', { name: 'Format' }));
    expect(cm.state.doc.toString()).toBe('<!-- top -->\n<div>\n  <p>\n    Hi\n  </p>\n</div>');
    const formatted = cm.state.doc.toString();
    await userEvent.click(screen.getByRole('button', { name: 'Format' }));
    expect(cm.state.doc.toString()).toBe(formatted);

    const wrap = screen.getByRole('button', { name: 'Wrap long lines' });
    await userEvent.click(wrap);
    expect(wrap).toHaveAttribute('aria-pressed', 'true');

    await userEvent.click(screen.getByRole('button', { name: 'Load JSON' }));
    expect(cm.state.doc.toString()).toBe('{"a":1}');
    await userEvent.click(screen.getByRole('button', { name: 'As JSON' }));
    expect(host).toHaveAttribute('data-language', 'json');
    await userEvent.click(screen.getByRole('button', { name: 'Format' }));
    expect(cm.state.doc.toString()).toBe('{\n  "a": 1\n}');

    await userEvent.click(screen.getByRole('button', { name: 'Toggle read only' }));
    expect(screen.queryByRole('button', { name: 'Format' })).not.toBeInTheDocument();
    expect(content).toHaveAttribute('contenteditable', 'false');
    view.unmount();
  });

  it('shows plain text without Format and works without a change handler', async () => {
    render(<Code language="text" wrap onChange={undefined} start="plain" />);
    await screen.findByRole('textbox', { name: 'Template' });
    expect(screen.queryByRole('button', { name: 'Format' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Wrap long lines' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('works read-only with no change handler', async () => {
    const view = themed(<CodeEditor label="Payload" language="json" value='{"a":1}' readOnly />);
    await screen.findByRole('textbox', { name: 'Payload' });
    view.rerender(<ColorModeProvider initial="light"><CodeEditor label="Payload" language="json" value='{"b":2}' readOnly /></ColorModeProvider>);
    expect(screen.getByRole('textbox', { name: 'Payload' })).toHaveTextContent('{"b":2}');
  });
});

describe('HtmlPreview', () => {
  it('adds a base target to the document', () => {
    expect(previewDocument('<html><head lang="en"><title>x</title></head><body>Hi</body></html>')).toBe('<html><head lang="en"><base target="_blank"><title>x</title></head><body>Hi</body></html>');
    expect(previewDocument('<p>Hi</p>')).toBe('<!DOCTYPE html><html><head><meta charset="utf-8"><base target="_blank"></head><body><p>Hi</p></body></html>');
    expect(previewDocument('<header>Hi</header>')).toContain('<base target="_blank"></head><body><header>Hi</header>');
    expect(PREVIEW_WIDTHS).toEqual({ desktop: 640, phone: 375 });
  });

  it('shows the HTML in a sandboxed frame at desktop or phone width and full screen', async () => {
    const onDeviceChange = vi.fn();
    themed(<HtmlPreview html="<p>Hello</p>" title="Email" onDeviceChange={onDeviceChange} loading height={400} />);
    const frame = screen.getByTitle('Email');
    expect(frame).toHaveAttribute('sandbox', 'allow-popups allow-popups-to-escape-sandbox');
    expect(frame.getAttribute('srcdoc')).toContain('<p>Hello</p>');
    expect(screen.getByRole('progressbar', { name: 'Rendering preview' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Phone width' }));
    expect(onDeviceChange).toHaveBeenCalledWith('phone');
    expect(screen.getByRole('button', { name: 'Phone width' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(screen.getByRole('button', { name: 'Phone width' }));
    expect(onDeviceChange).toHaveBeenCalledTimes(1);
    await userEvent.click(screen.getByRole('button', { name: 'Full screen preview' }));
    const dialog = await screen.findByRole('dialog', { name: /Email/ });
    expect(within(dialog).getByTitle('Email (full screen)')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close preview' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Full screen preview' }));
    await screen.findByRole('dialog');
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('follows a device set from outside and shows an error instead of the preview', async () => {
    themed(<HtmlPreview html="<p>x</p>" device="phone" error="Line 3: unknown tag" />);
    expect(screen.getByRole('alert')).toHaveTextContent('Line 3: unknown tag');
    expect(screen.queryByTitle('Preview')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Full screen preview' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Phone width' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(screen.getByRole('button', { name: 'Desktop width' }));
    expect(screen.getByRole('button', { name: 'Phone width' })).toHaveAttribute('aria-pressed', 'true');
  });
});

import { render, screen } from '@testing-library/react';
import { QrCode } from './QrCode.tsx';
import { qr, qrSvg } from './qr.ts';

describe('QR codes', () => {
  /** A short fingerprint; the expected ones are of codes made by the `qrcode` package for the same texts. */
  const print = (text: string) => qr(text).map((r) => r.map(Number).join('')).reduce((h, row) => [...row].reduce((n, c) => (Math.imul(n, 31) + Number(c) + 7) >>> 0, h), 17);

  it('makes the same code as the reference for every size', () => {
    expect(REFERENCE.map(([n]) => [n, print(address(n))])).toEqual(REFERENCE);
  });

  it('draws it with its border, and says when a text is too long', () => {
    expect(qrSvg('https://a.example')).toContain('viewBox="0 0 33 33"');
    expect(() => qr('a'.repeat(214))).toThrow('This text is too long for a QR code.');
  });

  it('shows it in a page, and nothing for a text that is too long', () => {
    const { rerender, container } = render(<QrCode text="SKU-1" />);
    expect(screen.getByRole('img', { name: 'QR code for SKU-1' })).toHaveAttribute('viewBox', '0 0 29 29');
    rerender(<QrCode text="SKU-1" label="Scan me" size={40} />);
    expect(screen.getByRole('img', { name: 'Scan me' })).toBeInTheDocument();
    rerender(<QrCode text={'a'.repeat(214)} />);
    expect(container).toBeEmptyDOMElement();
  });
});

const address = (n: number) => 'https://m.example.com/api/r/acme/'.padEnd(n, 'ab9-zQ').slice(0, n);
const REFERENCE: Array<[number, number]> = [[5, 1212483480], [15, 2802461226], [40, 3957100930], [60, 3883695358], [80, 3161321926], [100, 1764631753], [120, 1759426455], [150, 2371582705], [179, 2942184203], [213, 747832063]];

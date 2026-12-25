/** Paper from the browser: slips of 58 or 80 mm as thermal printers take them. A slip prints alone, without its page. */
import Box from '@mui/material/Box';
import GlobalStyles from '@mui/material/GlobalStyles';
import Typography from '@mui/material/Typography';
import { useEffect, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { Ticket } from './api.ts';

export type Paper = '58' | '80';

/** While printing, only the slip is on paper, as wide as the roll less its edges. */
const only = (paper: Paper) => ({
  '@media print': {
    '@page': { size: `${paper}mm auto`, margin: 4 },
    'body *': { visibility: 'hidden' },
    '.pos-slip, .pos-slip *': { visibility: 'visible' },
    '.pos-slip': { position: 'absolute', left: 0, top: 0, width: `${Number(paper) - 8}mm !important` },
    '.pos-no-print': { display: 'none !important' },
  },
});

export function Slip({ paper, children }: Readonly<{ paper: Paper; children: ReactNode }>) {
  return (
    <>
      <GlobalStyles styles={only(paper)} />
      <Box className="pos-slip" sx={{ fontFamily: 'monospace', fontSize: paper === '58' ? 11 : 13, p: 1, bgcolor: '#fff', color: '#000' }}>{children}</Box>
    </>
  );
}

/** Prints a slip that is not on the screen, once, and says when the print window closed. */
export function PrintNow({ paper, onDone, children }: Readonly<{ paper: Paper; onDone: () => void; children: ReactNode }>) {
  useEffect(() => { window.print(); onDone(); }, []); // eslint-disable-line react-hooks/exhaustive-deps -- once for each slip
  return createPortal(<Box sx={{ display: 'none', '@media print': { display: 'block' } }}><Slip paper={paper}>{children}</Slip></Box>, document.body);
}

const Text = ({ children, big, center }: Readonly<{ children: ReactNode; big?: boolean; center?: boolean }>) => (
  <Typography sx={{ fontFamily: 'inherit', fontSize: big ? '1.4em' : 'inherit', fontWeight: big ? 700 : 400, textAlign: center ? 'center' : 'left', color: '#000' }}>{children}</Typography>
);

/** A kitchen ticket as it prints; one that was printed before says so, so that it is not made twice. */
export function TicketSlip({ ticket, again, station }: Readonly<{ ticket: Ticket; again: boolean; station: string }>) {
  return (
    <>
      {again && <Text big center>PRINTED AGAIN</Text>}
      <Text big center>{[ticket.number, ticket.table].filter(Boolean).join(' · ')}</Text>
      <Text center>{[station, new Date(ticket.sentAt).toLocaleTimeString()].filter(Boolean).join(' · ')}</Text>
      <hr />
      {ticket.items.map((line, i) => <Text key={`${line}-${i}`} big>{line}</Text>)}
      {ticket.note && <><hr /><Text>{`Note: ${ticket.note}`}</Text></>}
    </>
  );
}

/** What a printer test prints: the width of the paper, so that a cut-off edge shows. */
export function TestSlip({ shop, paper }: Readonly<{ shop: string; paper: Paper }>) {
  return (
    <>
      <Text big center>{shop}</Text>
      <Text center>{`Printer test · ${paper} mm`}</Text>
      <hr />
      <Text>1234567890</Text>
      <Text center>If both edges show, the paper is right.</Text>
      <hr />
    </>
  );
}

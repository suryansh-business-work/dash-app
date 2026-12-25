/** Units that suit a buyer, or buyers a unit suits, best first with the reasons. */
import { QuickAdd, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { ForBuyer, ForUnit } from './api.ts';
import { Line, Lines, Loaded, money, Page, Picker, useDesk, useOptions } from './common.tsx';

const Score = ({ n }: Readonly<{ n: number }>) => <Chip size="small" label={`${n}%`} color={n >= 70 ? 'success' : n >= 40 ? 'warning' : 'default'} />;

function Units({ data }: Readonly<{ data: ForBuyer }>) {
  const desk = useDesk('matching');
  return (
    <Lines title={`Units for ${data.buyer.name}`} empty="No unit on sale fits this buyer.">
      {data.matches.map((m) => (
        <Line
          key={m.id} main={`${m.number} · ${m.project}`}
          detail={`${[m.configuration, `${m.carpetArea} sq ft`, m.facing, money(m.price)].filter(Boolean).join(' · ')} — ${m.why.join(', ')}`}
          end={<Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}><Score n={m.score} /><Button onClick={() => desk.open('quotes', `/new?unit=${m.id}&buyer=${data.buyer.id}`)}>Cost sheet</Button></Stack>}
        />
      ))}
    </Lines>
  );
}

function Buyers({ data }: Readonly<{ data: ForUnit }>) {
  const desk = useDesk('matching');
  return (
    <Lines title={`Buyers for ${data.unit.number}`} empty="No open buyer fits this unit.">
      {data.matches.map((m) => (
        <Line
          key={m.id} main={m.name} detail={`${[m.phone, m.email, m.stage].filter(Boolean).join(' · ')} — ${m.why.join(', ')}`}
          end={<Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}><Score n={m.score} /><Button onClick={() => desk.open('quotes', `/new?unit=${data.unit.id}&buyer=${m.id}`)}>Cost sheet</Button></Stack>}
        />
      ))}
    </Lines>
  );
}

export function Matching({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('matching');
  const { definition, org } = usePortal();
  const [adding, setAdding] = useState(false);
  const buyer = desk.query.get('buyer') ?? '';
  const unit = desk.query.get('unit') ?? '';
  const buyers = useOptions('buyers');
  const units = useOptions('units', 'number', { status: 'available' });
  const forBuyer = useApi<ForBuyer>(buyer ? desk.api(`match/buyer/${buyer}`) : null);
  const forUnit = useApi<ForUnit>(unit ? desk.api(`match/unit/${unit}`) : null);
  return (
    <Page title={title} description="By budget, configuration, location, area and facing.">
      <Stack direction="row" sx={{ gap: 2, flexWrap: 'wrap' }}>
        <Picker label="Buyer" value={buyer} options={buyers} onChange={(b) => desk.go(`?buyer=${b}`)} none="" add={{ label: '+ Add new buyer', onClick: () => setAdding(true) }} />
        <Picker label="Unit on sale" value={unit} options={units} onChange={(u) => desk.go(`?unit=${u}`)} none="" />
      </Stack>
      {adding && (
        <QuickAdd
          org={org.slug} module={definition.modules.find((m) => m.id === 'buyers')!} onClose={() => setAdding(false)}
          onAdded={(made) => { setAdding(false); desk.go(`?buyer=${made.id}`); }}
        />
      )}
      {buyer && <Loaded state={forBuyer}>{(d) => <Units data={d} />}</Loaded>}
      {unit && <Loaded state={forUnit}>{(d) => <Buyers data={d} />}</Loaded>}
      {!buyer && !unit && <Typography color="text.secondary">Choose a buyer or a unit.</Typography>}
    </Page>
  );
}

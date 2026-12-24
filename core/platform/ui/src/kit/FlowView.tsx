/** How a flow is looked at: zoom, the whole flow at once, full screen, and a small map of a larger one. */
import FitScreen from '@mui/icons-material/FitScreen';
import Fullscreen from '@mui/icons-material/Fullscreen';
import FullscreenExit from '@mui/icons-material/FullscreenExit';
import ZoomIn from '@mui/icons-material/ZoomIn';
import ZoomOut from '@mui/icons-material/ZoomOut';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import { useEffect, useState, type PointerEvent, type ReactNode, type RefObject } from 'react';
import { t } from '../i18n/texts.ts';
import { tokens } from '../theme.ts';
import { FLOW_NODE_HEIGHT, FLOW_NODE_WIDTH, type FlowNode } from './FlowEditor.tsx';

const ZOOMS = [0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1, 1.2, 1.5];
const MAP_WIDTH = 150;

/** The largest zoom up to 100% that shows a canvas of `width` by `height` whole in `box`, or the smallest there is. */
export function fitZoom(box: Pick<HTMLElement, 'clientWidth' | 'clientHeight'>, width: number, height: number): number {
  const most = Math.min(1, box.clientWidth / width, box.clientHeight / height);
  return ZOOMS.findLast((z) => z <= most) ?? ZOOMS[0]!;
}

function Tool({ label, disabled, onClick, children }: Readonly<{ label: string; disabled?: boolean; onClick: () => void; children: ReactNode }>) {
  return (
    <Tooltip title={label}>
      <span><IconButton size="small" aria-label={label} disabled={disabled} onClick={onClick}>{children}</IconButton></span>
    </Tooltip>
  );
}

type ViewProps = Readonly<{ zoom: number; onZoom: (zoom: number) => void; onFit: () => void; full: boolean; onFull: (full: boolean) => void }>;

export function FlowView({ zoom, onZoom, onFit, full, onFull }: ViewProps) {
  const at = ZOOMS.indexOf(zoom);
  return (
    <Stack direction="row" role="group" aria-label={t('View')} sx={{ justifyContent: 'flex-end', alignItems: 'center', gap: 0.5 }}>
      <Tool label={t('Zoom out')} disabled={at === 0} onClick={() => onZoom(ZOOMS[at - 1]!)}><ZoomOut fontSize="small" /></Tool>
      <Button size="small" color="inherit" aria-label={t('Back to 100%')} onClick={() => onZoom(1)}>{`${Math.round(zoom * 100)}%`}</Button>
      <Tool label={t('Zoom in')} disabled={at === ZOOMS.length - 1} onClick={() => onZoom(ZOOMS[at + 1]!)}><ZoomIn fontSize="small" /></Tool>
      <Tool label={t('Show the whole flow')} onClick={onFit}><FitScreen fontSize="small" /></Tool>
      <Tool label={full ? t('Leave full screen') : t('Full screen')} onClick={() => onFull(!full)}>{full ? <FullscreenExit fontSize="small" /> : <Fullscreen fontSize="small" />}</Tool>
    </Stack>
  );
}

type MapProps = Readonly<{ canvas: RefObject<HTMLElement | null>; nodes: readonly FlowNode[]; width: number; height: number; zoom: number; selected: string | null }>;

/** The whole flow in a corner, with the part on screen framed; a press goes there. Keyboards reach every step without it. */
export function FlowMap({ canvas, nodes, width, height, zoom, selected }: MapProps) {
  const [seen, setSeen] = useState({ x: 0, y: 0, w: 0, h: 0 });
  useEffect(() => {
    const box = canvas.current!.parentElement!;
    const look = () => setSeen({ x: box.scrollLeft / zoom, y: box.scrollTop / zoom, w: box.clientWidth / zoom, h: box.clientHeight / zoom });
    look();
    const sizes = new ResizeObserver(look);
    sizes.observe(box);
    box.addEventListener('scroll', look);
    return () => {
      sizes.disconnect();
      box.removeEventListener('scroll', look);
    };
  }, [canvas, zoom, width, height]);
  const go = (event: PointerEvent<SVGSVGElement>) => {
    const box = canvas.current!.parentElement!;
    const map = event.currentTarget.getBoundingClientRect();
    const scale = width / MAP_WIDTH;
    box.scrollLeft = ((event.clientX - map.left) * scale - seen.w / 2) * zoom;
    box.scrollTop = ((event.clientY - map.top) * scale - seen.h / 2) * zoom;
  };
  return (
    <Paper variant="outlined" aria-hidden="true" sx={{ position: 'absolute', right: 16, bottom: 16, lineHeight: 0, maxHeight: 200, overflow: 'hidden', opacity: 0.9, display: { xs: 'none', sm: 'block' } }}>
      <svg data-testid="flow-map" width={MAP_WIDTH} height={(MAP_WIDTH * height) / width} viewBox={`0 0 ${width} ${height}`} style={{ cursor: 'pointer' }} onPointerDown={go}>
        {nodes.map((n) => <rect key={n.id} x={n.x} y={n.y} width={FLOW_NODE_WIDTH} height={FLOW_NODE_HEIGHT} rx={8} style={{ fill: n.id === selected ? tokens.accent : tokens.textSecondary }} />)}
        <rect x={seen.x} y={seen.y} width={seen.w} height={seen.h} fill="none" style={{ stroke: tokens.accent }} strokeWidth={width / 75} />
      </svg>
    </Paper>
  );
}
